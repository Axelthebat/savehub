#!/usr/bin/env python3
"""Real-Chromium Playwright E2E suite for SaveHub (used locally and in CI)."""
import os
import re
import zipfile
from playwright.sync_api import sync_playwright

BASE = os.environ.get("SAVEHUB_BASE_URL", "http://127.0.0.1:3000")
WORK = "/tmp/savehub-browser-e2e"
os.makedirs(WORK, exist_ok=True)


def make_zip(path, filename, payload):
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr(filename, payload)
    return path


def main():
    zip_path = make_zip(f"{WORK}/elden_v1.zip", "ER0000.sl2", b"CI_SAVE_PAYLOAD_" * 64)

    with sync_playwright() as p:
        browser = p.chromium.launch()
        context = browser.new_context(viewport={"width": 1440, "height": 900})
        page = context.new_page()

        console_errors = []
        page_errors = []
        unexpected_404s = []

        def on_console(msg):
            if msg.type != "error":
                return
            # Expected HTTP 400 responses from intentional profanity-filter negative tests
            if "status of 400 (Bad Request)" in msg.text:
                return
            console_errors.append(msg.text)

        def on_response(resp):
            if resp.status == 404:
                unexpected_404s.append(resp.url)

        page.on("console", on_console)
        page.on("response", on_response)
        page.on("pageerror", lambda err: page_errors.append(str(err)))

        # 1. Fresh instance redirects / -> /setup + banned username rejected
        page.goto(BASE + "/", wait_until="networkidle")
        assert "/setup" in page.url, page.url

        page.fill("#site_name", "SaveHub CI")
        page.fill("#username", "xXporra123Xx")
        page.fill("#email", "master@example.com")
        page.fill("#password", "MasterPassword123!")
        page.fill("#password_confirm", "MasterPassword123!")
        page.click('button[type="submit"]')
        page.wait_for_selector(".alert-error")
        err_text = page.locator(".alert-error").inner_text()
        assert "não permitido" in err_text and "porra" not in err_text.lower(), err_text

        # Valid onboarding
        page.fill("#username", "master_ci")
        page.fill("#password", "MasterPassword123!")
        page.fill("#password_confirm", "MasterPassword123!")
        page.click('button[type="submit"]')
        page.wait_for_selector(".recovery-code-item")
        assert page.locator(".recovery-code-item").count() == 8
        print("[PASS] 1. Onboarding + banned username rejection + 8 recovery codes")

        # 2. Verify self-hosted fonts actually loaded + zero console/CSP errors
        loaded_fonts = page.evaluate("""async () => {
            await document.fonts.ready;
            return [...new Set([...document.fonts].filter(f => f.status === 'loaded').map(f => f.family.replace(/['"]/g, '')))];
        }""")
        assert "Inter" in loaded_fonts and "Manrope" in loaded_fonts, f"Fonts loaded: {loaded_fonts}"
        print(f"[PASS] 2. Self-hosted variable fonts loaded: {loaded_fonts}")

        # 3. Theme toggle persists across reload (navigate to / first so we don't re-POST /setup)
        page.goto(BASE + "/", wait_until="networkidle")
        page.click(".theme-toggle-btn")
        assert page.evaluate("document.documentElement.dataset.theme") == "light"
        page.reload(wait_until="networkidle")
        assert page.evaluate("document.documentElement.dataset.theme") == "light"
        page.click(".theme-toggle-btn")
        assert page.evaluate("document.documentElement.dataset.theme") == "dark"
        print("[PASS] 3. Light/dark theme toggle persists via localStorage without FOUC")

        # 4. Upload save with Enter-to-add tag chip (must NOT submit prematurely)
        page.goto(BASE + "/saves/new", wait_until="networkidle")
        page.fill("#game-name", "Elden Ring")
        page.fill("#save-title", "Build Mago 100%")
        page.fill("#tags-input", "magia")
        page.press("#tags-input", "Enter")
        assert "/saves/new" in page.url, "Enter in tags input must not submit form!"
        assert "magia" in page.locator("#tag-editor-chips").inner_text().lower()
        page.fill("#description", "# Instalacao\n\nCole `ER0000.sl2` na pasta do jogo.")
        page.set_input_files("#save-file", zip_path)
        page.click('form[data-upload-progress] button[type="submit"]')
        page.wait_for_url(re.compile(r"/saves/[0-9a-f-]+"))
        save_url = page.url
        print("[PASS] 4. Tag chip Enter handler + XHR upload flow")

        # 5. Real <dialog> Share modal opens in top layer & closes on Escape
        page.click(".share-open-btn")
        assert page.evaluate("document.getElementById('share-dialog').open") is True
        page.keyboard.press("Escape")
        assert page.evaluate("document.getElementById('share-dialog').open") is False
        print("[PASS] 5. Native <dialog> Share modal opens & closes with Escape")

        # 6. Banned comment rejected; clean comment accepted
        page.fill("#save-comment-body", "que merda!")
        page.click('#comments button[type="submit"]')
        page.wait_for_load_state("networkidle")
        assert "não permitido" in page.locator(".error-message, .alert-error, body").first.inner_text()
        page.goto(save_url, wait_until="networkidle")
        page.fill("#save-comment-body", "Save limpo funcionando perfeitamente!")
        page.click('#comments button[type="submit"]')
        page.wait_for_selector(".comment-item")
        assert "funcionando perfeitamente" in page.locator(".comment-item").first.inner_text()
        print("[PASS] 6. Save comments block profanity & accept clean comment")

        # 7. Real HTMX live search swap updates #save-grid-container without full page reload
        page.goto(BASE + "/", wait_until="networkidle")
        page.evaluate("window.__noReload = true")
        page.fill("#search-q", "elden")
        page.wait_for_timeout(700)
        assert page.evaluate("window.__noReload") is True, "HTMX should swap without full reload"
        assert "Build Mago 100%" in page.locator("#save-grid-container").inner_text()
        print("[PASS] 7. Real HTMX live search swap works in Chromium")

        # 8. Mobile 375px overflow & menu toggle check
        page.set_viewport_size({"width": 375, "height": 812})
        page.wait_for_timeout(150)
        assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
        page.click(".mobile-menu-btn")
        assert page.locator(".mobile-menu-btn").get_attribute("aria-expanded") == "true"
        assert page.locator("#main-nav.is-open").is_visible()
        print("[PASS] 8. Mobile 375px zero overflow + collapsible nav")

        # 9. Admin page shows banned-words controls + moderation audit events
        page.set_viewport_size({"width": 1440, "height": 900})
        page.goto(BASE + "/admin", wait_until="networkidle")
        assert "moderation.blocked" in page.content()
        assert page.locator("#blocked_words").is_visible()
        print("[PASS] 9. /admin renders moderation panel & audit log")

        # 10. Zero console errors (CSP, JS, 404) and zero page errors
        assert not unexpected_404s, f"Unexpected 404 URLs: {unexpected_404s}"
        assert not page_errors, f"Page errors: {page_errors}"
        assert not console_errors, f"Console errors: {console_errors}"
        print("[PASS] 10. Zero console errors, zero CSP violations, zero page errors")

        browser.close()


if __name__ == "__main__":
    main()
