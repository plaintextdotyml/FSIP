// Entry: sidebar, router, colour scheme, start without a project (welcome),
// demo driver in debug builds.
import "./i18n/setup.js";
import { api } from "./api.js";
import { clear, h, svgIcon } from "./shared/dom.js";
import { language, t } from "./shared/i18n/index.js";
import { go, onRoute, route } from "./shared/nav.js";
import { applyTheme } from "./shared/theme.js";
import { setHost } from "./shared/host.js";
import { fail } from "./ui.js";
import { welcomePage } from "./pages/welcome.js";
import { createPage } from "./pages/create.js";
import { overviewPage } from "./pages/overview.js";
import { itemsPage } from "./pages/items.js";
import { itemPage } from "./pages/item.js";
import { publishPage } from "./pages/publish.js";
import { storePage } from "./pages/store.js";
import { accountsPage } from "./pages/accounts.js";
import { keysPage } from "./pages/keys.js";
import { setupPage } from "./pages/setup.js";
import { cloudPage } from "./pages/cloud.js";
import { pagesPage } from "./pages/pages.js";
import { runDemo } from "./demo.js";

document.documentElement.lang = language();
document.title = t("app.name");

/** App state shared by the pages: start data and the open project. */
export const app = { state: null, project: null, openHint: null };

const root = document.getElementById("app");
const main = h("main", { class: "main", attrs: { id: "content", tabindex: "-1" } });
const NAV = [
  ["overview", "nav.overview", "monitor"],
  ["items", "nav.items", "library"],
  ["pages", "nav.pages", "copy"],
  ["publish", "nav.publish", "update"],
  ["store", "nav.store", "store"],
  ["accounts", "nav.accounts", "user"],
  ["keys", "nav.keys", "key"],
];
const navButtons = NAV.map(([page, key, ico]) => h("button", { class: "nav-item", attrs: { "data-page": page, "data-action": `nav-${page}` }, onClick: () => go({ page }) }, svgIcon(ico), h("span", { class: "nav-text" }, t(key))));
const projectBox = h("div", { class: "nav-project" });
const sidebar = h("aside", { class: "sidebar", ariaLabel: t("nav.sidebar") },
  h("div", { class: "brand" }, h("span", { class: "brand-mark brand-mark-studio", attrs: { "aria-hidden": "true" } }), h("span", { class: "brand-name nav-text" }, t("app.name"))),
  h("nav", { class: "nav", ariaLabel: t("nav.sections") }, ...navButtons),
  h("div", { class: "nav-spacer" }),
  projectBox);

/** Reloads the project summary (after changes) and repaints the sidebar. */
export async function refreshProject() {
  app.project = await api.projectSummary().catch(() => null);
  paintProject();
  return app.project;
}

function paintProject() {
  clear(projectBox);
  const p = app.project;
  if (!p)
    return;
  projectBox.append(
    h("div", { class: "nav-project-name nav-text", title: p.dir }, p.name),
    h("div", { class: "nav-project-id text-xs mono nav-text", title: p.server_id }, p.server_id.slice(7, 19)),
    h("button", { class: "btn btn-quiet btn-sm", attrs: { "data-action": "project-close" }, onClick: async () => {
      await api.projectClose().catch(fail);
      app.project = null;
      app.state = await api.appState().catch(() => app.state);
      go({ page: "welcome" });
    } }, svgIcon("logout"), h("span", { class: "nav-text" }, t("nav.close"))));
}

function render(r) {
  clear(main);
  const needsProject = !["welcome", "create"].includes(r.page);
  if (needsProject && !app.project) {
    go({ page: "welcome" });
    return;
  }
  document.body.classList.toggle("no-project", !needsProject);
  navButtons.forEach((b) => {
    const on = b.dataset.page === r.page || (r.page === "item" && b.dataset.page === "items") || ((r.page === "setup" || r.page === "cloud") && b.dataset.page === "store");
    b.classList.toggle("active", on);
    if (on)
      b.setAttribute("aria-current", "page");
    else
      b.removeAttribute("aria-current");
  });
  const page = h("div", { class: `page page-${r.page}` });
  main.appendChild(page);
  main.scrollTop = 0;
  switch (r.page) {
    case "welcome":
      welcomePage(page, app);
      break;
    case "create":
      createPage(page, app, r.step ?? 0);
      break;
    case "overview":
      overviewPage(page, app);
      break;
    case "items":
      itemsPage(page);
      break;
    case "item":
      itemPage(page, r.id ?? null, r.tab ?? "page");
      break;
    case "pages":
      pagesPage(page);
      break;
    case "publish":
      publishPage(page, app);
      break;
    case "store":
      storePage(page, app, r.tab ?? "general");
      break;
    case "accounts":
      accountsPage(page, r.tab ?? "rights");
      break;
    case "keys":
      keysPage(page, app, r.tab ?? "keys");
      break;
    case "setup":
      setupPage(page, app, r);
      break;
    case "cloud":
      cloudPage(page, app);
      break;
  }
}

root.append(sidebar, main);
window.addEventListener("studio-project", () => refreshProject());
setHost({ asset: (_server, hash) => api.asset(hash), openLink: () => undefined });
const scheme = window.matchMedia("(prefers-color-scheme: dark)");
applyTheme("system");
scheme.addEventListener("change", () => applyTheme("system"));
onRoute(render);

api.appState().then(async (s) => {
  app.state = s;
  app.project = s.project;
  // "Open the last store on start": only with a saved passphrase; a saved one that
  // no longer fits leads to the welcome page with a hint.
  if (!app.project && s.open_last) {
    try {
      app.project = await api.projectAutoOpen();
    }
    catch (e) {
      const p = e && typeof e === "object" && e.params ? e.params : {};
      if (p.stored === "wrong")
        app.openHint = { dir: s.recent?.[0] ?? "", wrong: true };
      else
        fail(e);
    }
  }
  paintProject();
  go({ page: app.project ? "overview" : "welcome" });
  const script = await api.demoScript().catch(() => null);
  if (script)
    runDemo(script);
}, (e) => {
  fail(e);
  go({ page: "welcome" });
});
export { route };
