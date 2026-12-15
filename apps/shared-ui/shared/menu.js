// Reusable menu (ARIA role=menu/menuitem): arrow keys, Home/End,
// first letter, Enter/Space, Esc, Tab; closes on outside click and
// adapts to the window edge.
import { h, svgIcon } from "./dom.js";

/**
 * @typedef {{ label: string, icon?: string, onSelect?: () => void | Promise<void>,
 *   disabled?: boolean, danger?: boolean, checked?: boolean, hint?: string }} MenuItem
 * @typedef {MenuItem | "separator"} MenuEntry
 */

let current = null;
/** Trigger whose click just closed the menu (toggle instead of reopening). */
let closedBy = null;

/** Closes an open menu (returns focus to the trigger). */
export function closeMenu(restoreFocus = true) {
  if (!current)
    return;
  const { el, opener, cleanup } = current;
  current = null;
  cleanup();
  el.remove();
  opener?.setAttribute("aria-expanded", "false");
  if (restoreFocus && opener && document.contains(opener))
    opener.focus();
}

const MARGIN = 8;

function place(el, at) {
  const vw = document.documentElement.clientWidth;
  const vh = document.documentElement.clientHeight;
  const r = el.getBoundingClientRect();
  let x = at.x;
  let y = at.y;
  if (x + r.width > vw - MARGIN)
    x = Math.max(MARGIN, (at.alignRight ?? x) - r.width);
  if (y + r.height > vh - MARGIN)
    y = Math.max(MARGIN, (at.above ?? vh - MARGIN) - r.height);
  el.style.left = `${Math.round(Math.min(Math.max(MARGIN, x), vw - r.width - MARGIN))}px`;
  el.style.top = `${Math.round(Math.max(MARGIN, y))}px`;
}

/**
 * Opens a menu at an element (below it) or at a mouse position.
 * `header`: content above the items (not focusable), e.g. who is signed in.
 * @param {{ items: MenuEntry[], label: string, anchor?: HTMLElement, point?: {x: number, y: number}, opener?: HTMLElement, header?: Node | null, cls?: string, alignEnd?: boolean }} o
 */
export function openMenu(o) {
  closeMenu(false);
  const buttons = [];
  const el = h("div", { class: `menu${o.cls ? ` ${o.cls}` : ""}`, role: "menu", ariaLabel: o.label, attrs: { tabindex: "-1" } });
  if (o.header)
    el.appendChild(h("div", { class: "menu-head", role: "presentation" }, o.header));
  for (const it of o.items) {
    if (it === "separator") {
      el.appendChild(h("div", { class: "menu-sep", role: "separator" }));
      continue;
    }
    const checkable = typeof it.checked === "boolean";
    const b = h("button", {
      class: `menu-item${it.danger ? " menu-danger" : ""}`,
      role: checkable ? "menuitemcheckbox" : "menuitem",
      disabled: it.disabled,
      attrs: { tabindex: "-1", "aria-checked": checkable ? String(it.checked) : null, "aria-disabled": it.disabled ? "true" : null },
      onClick: () => {
        if (it.disabled)
          return;
        closeMenu(true);
        it.onSelect?.();
      },
    }, h("span", { class: "menu-ico" }, checkable ? (it.checked ? svgIcon("check") : null) : it.icon ? svgIcon(it.icon) : null), h("span", { class: "menu-label" }, it.label), it.hint ? h("span", { class: "menu-hint" }, it.hint) : null);
    b.addEventListener("pointermove", () => {
      if (!it.disabled && document.activeElement !== b)
        b.focus();
    });
    if (!it.disabled)
      buttons.push(b);
    el.appendChild(b);
  }
  const focusAt = (i) => {
    if (!buttons.length)
      return;
    buttons[(i + buttons.length) % buttons.length].focus();
  };
  const idx = () => buttons.indexOf(/** @type {HTMLButtonElement} */ (document.activeElement));
  el.addEventListener("keydown", (e) => {
    switch (e.key) {
      case "ArrowDown":
        focusAt(idx() + 1);
        break;
      case "ArrowUp":
        focusAt(idx() < 0 ? -1 : idx() - 1);
        break;
      case "Home":
        focusAt(0);
        break;
      case "End":
        focusAt(-1);
        break;
      case "Escape":
        closeMenu(true);
        break;
      case "Tab":
        closeMenu(true);
        break;
      default: {
        if (e.key.length === 1 && /\S/.test(e.key)) {
          const k = e.key.toLocaleLowerCase();
          const start = idx() + 1;
          for (let n = 0; n < buttons.length; n++) {
            const b = buttons[(start + n) % buttons.length];
            if (b.textContent?.trim().toLocaleLowerCase().startsWith(k)) {
              b.focus();
              break;
            }
          }
          break;
        }
        return;
      }
    }
    e.preventDefault();
    e.stopPropagation();
  });
  document.body.appendChild(el);
  let at;
  if (o.anchor) {
    const r = o.anchor.getBoundingClientRect();
    at = { x: o.alignEnd ? r.right : r.left, y: r.bottom + 4, alignRight: r.right, above: r.top - 4 };
  }
  else {
    const p = o.point ?? { x: 0, y: 0 };
    at = { x: p.x, y: p.y, alignRight: p.x, above: p.y };
  }
  place(el, at);
  const outside = (e) => {
    const t = /** @type {Node} */ (e.target);
    if (el.contains(t))
      return;
    closedBy = opener && opener.contains(t) ? opener : null;
    closeMenu(false);
  };
  const onBlurWindow = () => closeMenu(false);
  const onResize = () => closeMenu(false);
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("blur", onBlurWindow);
  window.addEventListener("resize", onResize);
  document.querySelector(".main")?.addEventListener("scroll", onResize, { once: true });
  const opener = o.opener ?? o.anchor ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
  opener?.setAttribute("aria-expanded", "true");
  current = {
    el,
    opener,
    cleanup: () => {
      document.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("blur", onBlurWindow);
      window.removeEventListener("resize", onResize);
    },
  };
  focusAt(0);
  return el;
}

/** Did a click on `opener` just close the menu? (Then do not reopen.) */
export function justClosedBy(opener) {
  const r = closedBy === opener;
  closedBy = null;
  return r;
}

/** Is a menu open right now? */
export function menuOpen() {
  return current !== null;
}

/** Shortcut for the context menu (Menu key or Shift+F10). */
export function isMenuKey(e) {
  return e.key === "ContextMenu" || (e.shiftKey && e.key === "F10");
}
