// Demo driver (debug builds only, when the core hands out a script): fills fields,
// clicks actions and asks the demo script for screenshots. Used for documentation
// screenshots under Xvfb; never active in release builds.
import { api } from "./api.js";
import { demoDrop } from "./form.js";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitFor(selector, ms = 20000) {
  const until = Date.now() + ms;
  while (Date.now() < until) {
    const el = document.querySelector(selector);
    if (el && !el.closest("[hidden]"))
      return el;
    await sleep(100);
  }
  return null;
}

function setValue(el, value) {
  if (el instanceof HTMLInputElement && el.type === "checkbox")
    el.checked = !!value;
  else
    el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

/** Runs the steps: `fill`, `click`, `wait`, `shot`, `sleep`, `enter`, `drop`. */
export async function runDemo(script) {
  for (const s of script.steps ?? []) {
    if (s.sleep)
      await sleep(s.sleep);
    if (s.wait)
      await waitFor(s.wait, s.timeout ?? 60000);
    if (s.fill) {
      for (const [name, value] of Object.entries(s.fill)) {
        const el = await waitFor(`[name="${CSS.escape(name)}"]`);
        if (el)
          setValue(el, value);
      }
    }
    if (s.enter) {
      const el = await waitFor(`[name="${CSS.escape(s.enter)}"]`);
      el?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    }
    if (s.click) {
      const el = await waitFor(`[data-action="${CSS.escape(s.click)}"]`);
      if (el instanceof HTMLElement) {
        el.scrollIntoView({ block: "center" });
        el.click();
      }
    }
    if (s.drop) {
      const el = await waitFor(s.on ?? ".release-matrix");
      if (el)
        demoDrop(el, s.drop);
    }
    if (s.scroll) {
      const el = await waitFor(s.scroll);
      el?.scrollIntoView({ block: "start" });
    }
    if (s.shot) {
      await sleep(s.settle ?? 600);
      await api.demoShot(s.shot);
    }
  }
}
