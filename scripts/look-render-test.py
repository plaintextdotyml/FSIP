#!/usr/bin/env python3
"""Render tests for look@1 in the real client UI (draft section 9: A-01, A-02, A-06).

Loads apps/client/ui with apps/shared-ui/shared, as Tauri does, in Chromium
(Playwright) and answers the core's commands from fixtures written by the real
cores (Studio publishes a look via admin@1, the client syncs and resolves it):

  FSIP_UI_FIXTURES=/tmp/fx cargo test -j2 -p fsip-studio-core --test ui_fixtures \
      -- --ignored look_fixtures
  python3 scripts/look-render-test.py /tmp/fx

Checks for every template look (store page and product page, light and dark):
  A-01  the frame (framebar, name, fingerprint, tools) looks the same with and
        without a store look: equal pixels of the identity block and equal
        computed styles of every frame element;
  A-02  at five points of every visible guard plate (main button, price, age
        rating, legal lines, safety badges) the topmost element is the guard
        itself or one of its children, never a layer or effect of the store;
  A-06  every element drawn by the look (fills, layers, effects, veils, media)
        lets the pointer through (pointer-events: none), except the client's own
        video pause button.
Exit code 1 on any finding, 2 if Playwright or the fixtures are missing.
"""
import functools
import http.server
import json
import os
import shutil
import sys
import tempfile
import threading

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOOKS = ["klar", "arcade", "papier", "natur", "pixel", "winter", "kino"]

MOCK = """
(() => {
  const fx = () => window.__FX || {};
  window.__TAURI__ = {
    core: { invoke: async (cmd, args) => {
      const f = fx();
      if (cmd in f) { const v = f[cmd]; return typeof v === "function" ? v(args) : JSON.parse(JSON.stringify(v)); }
      return null;
    } },
    event: { listen: async () => () => undefined },
  };
  document.hasFocus = () => true;
})();
"""

FRAME_STYLES = """() => {
  const bar = document.querySelector('[data-frame="bar"]');
  if (!bar) return null;
  const props = ["color", "background-color", "font-family", "font-size", "font-weight", "opacity", "filter", "transform", "visibility"];
  return [bar, ...bar.querySelectorAll("*")].filter((e) => !e.hidden && !e.closest("[hidden]")).map((e) => {
    const s = getComputedStyle(e);
    return e.className.baseVal !== undefined ? "svg" : e.className + ":" + props.map((p) => s.getPropertyValue(p)).join("|");
  });
}"""

GUARDS = """() => {
  const out = [];
  for (const g of document.querySelectorAll(".stage.lk-on .guard")) {
    g.scrollIntoView({ block: "center" });
    const r = g.getBoundingClientRect();
    if (r.width < 4 || r.height < 4 || getComputedStyle(g).visibility === "hidden") continue;
    const pts = [[r.left + r.width / 2, r.top + r.height / 2], [r.left + 2, r.top + 2], [r.right - 2, r.top + 2], [r.left + 2, r.bottom - 2], [r.right - 2, r.bottom - 2]];
    for (const [x, y] of pts) {
      if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
      const top = document.elementFromPoint(x, y);
      if (!top || !(top === g || g.contains(top)))
        out.push(`${g.className} @${Math.round(x)},${Math.round(y)}: ${top ? top.tagName + "." + String(top.className.baseVal ?? top.className) : "nothing"}`);
    }
  }
  return { count: document.querySelectorAll(".stage.lk-on .guard").length, bad: out };
}"""

POINTER = """() => {
  const bad = [];
  const sel = ["lk-defs", "lk-fill", "lk-layers", "lk-layer", "lk-fx", "lk-img", "lk-vector", "lk-video", "lk-bg", "lk-gloss", "lk-veil", "lk-page-bg", "lk-viewport"];
  const drawn = document.querySelectorAll([...sel.map((c) => `.stage .${c}`), ".stage canvas", ".stage video"].join(", "));
  for (const e of drawn) {
    if (e.closest(".lk-video-pause") || e.closest(".guard")) continue;
    if (getComputedStyle(e).pointerEvents !== "none")
      bad.push(e.tagName + "." + String(e.className.baseVal ?? e.className));
  }
  return { count: drawn.length, bad };
}"""


def main():
    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print("look-render-test: Playwright for Python is missing (pip install playwright)", file=sys.stderr)
        return 2
    fx_dir = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("FSIP_UI_FIXTURES", "")
    if not fx_dir or not os.path.isfile(os.path.join(fx_dir, "look-client-store.json")):
        print("look-render-test: fixtures missing, see the header of this script", file=sys.stderr)
        return 2

    def load(name):
        with open(os.path.join(fx_dir, name + ".json"), encoding="utf-8") as f:
            return json.load(f)

    site = tempfile.mkdtemp(prefix="fsip-look-render-")
    shutil.copytree(os.path.join(ROOT, "apps/client/ui"), site, dirs_exist_ok=True)
    shutil.copytree(os.path.join(ROOT, "apps/shared-ui/shared"), os.path.join(site, "shared"))
    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *args):
            pass

    handler = functools.partial(Quiet, directory=site)
    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{httpd.server_address[1]}/index.html"

    servers = load("look-client-servers")
    sid = servers[0]["id"]
    base = {
        "settings": {"languages": ["en"], "country": "DE", "platform": "Linux x64", "version": "0.1.0", "allow_user_servers": True,
                     "store_look_user": True, "store_look_video": True, "store_look_fonts": True, "denied_steps": []},
        "servers": servers, "library": [], "downloads": [], "store_view": load("look-client-store"),
        "product": load("look-client-product"), "channels": [], "look_video_flashes": False,
        "server_sync": {"method": "unchanged", "snapshot_version": 2},
    }
    for name in ("client-uiprefs", "client-download-settings"):
        if os.path.isfile(os.path.join(fx_dir, name + ".json")):
            base[name.replace("client-", "").replace("-", "_").replace("uiprefs", "ui_prefs")] = load(name)
    routes = {"store": {"page": "store", "id": sid}, "product": {"page": "product", "id": sid, "item": "example.lantern.tetra"}}
    findings = []
    checked = {"guards": 0, "drawn": 0, "pages": 0}

    with sync_playwright() as p:
        exe = os.environ.get("FSIP_CHROME") or shutil.which("google-chrome") or None
        browser = p.chromium.launch(executable_path=exe, args=["--no-sandbox"])

        def render(look, page, dark):
            fx = dict(base)
            fx["store_look"] = load(f"look-{look}")
            assets = load(f"look-{look}-assets") if look != "off" else {}
            ctx = browser.new_context(viewport={"width": 1280, "height": 800}, device_scale_factor=1, locale="en-US",
                                      color_scheme="dark" if dark else "light", reduced_motion="reduce")
            pg = ctx.new_page()
            errors = []
            pg.on("pageerror", lambda e: errors.append(str(e)))
            pg.add_init_script(MOCK)
            pg.add_init_script("window.__FX = " + json.dumps(fx) + "; window.__ASSETS = " + json.dumps(assets) +
                               "; window.__FX.look_asset = (a) => window.__ASSETS[a.key];")
            pg.goto(url)
            pg.wait_for_timeout(500)
            pg.evaluate("r => import('/shared/nav.js').then(m => m.go(r))", routes[page])
            pg.wait_for_timeout(1200)
            for e in errors:
                findings.append(f"{look}/{page}: page error {e}")
            return pg

        for dark in (False, True):
            for page in routes:
                ref = render("off", page, dark)
                ref_styles = ref.evaluate(FRAME_STYLES)
                ref_id = ref.locator(".framebar-id").screenshot()
                ref.context.close()
                if not ref_styles:
                    findings.append(f"off/{page}: no frame")
                    continue
                for look in LOOKS:
                    tag = f"{look}/{page}/{'dark' if dark else 'light'}"
                    pg = render(look, page, dark)
                    checked["pages"] += 1
                    if not pg.locator(".stage.lk-on").count():
                        findings.append(f"{tag}: look not applied")
                    # A-01: frame unchanged (identity block pixel-equal, styles equal).
                    if pg.locator(".framebar-id").screenshot() != ref_id:
                        findings.append(f"{tag}: A-01 identity block of the frame differs")
                    styles = [s for s in pg.evaluate(FRAME_STYLES) if "motion-toggle" not in s]
                    if styles != [s for s in ref_styles if "motion-toggle" not in s]:
                        findings.append(f"{tag}: A-01 frame styles differ")
                    # A-06: drawn elements let the pointer through.
                    r = pg.evaluate(POINTER)
                    checked["drawn"] += r["count"]
                    findings += [f"{tag}: A-06 {b}" for b in r["bad"]]
                    # A-02: guards are on top.
                    r = pg.evaluate(GUARDS)
                    checked["guards"] += r["count"]
                    if page == "product" and r["count"] == 0:
                        findings.append(f"{tag}: A-02 no guard plates on the product page")
                    findings += [f"{tag}: A-02 {b}" for b in r["bad"]]
                    pg.context.close()
        browser.close()
    httpd.shutdown()
    shutil.rmtree(site, ignore_errors=True)
    for f in findings:
        print("look-render-test:", f, file=sys.stderr)
    print(f"look-render-test: {checked['pages']} pages, {checked['guards']} guard plates, {checked['drawn']} drawn elements, "
          f"{len(findings)} findings")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
