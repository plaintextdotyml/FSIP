// DOM helpers: server data reaches the DOM only as text (textContent) or as
// checked attributes – never via innerHTML (client guide §2.3, spec §1).

/** Attributes `h()` may set directly (fixed names, values as text). */
const SAFE_ATTRS = /^(aria-[a-z]+|role|dir|tabindex|id|for|name|min|max|step|maxlength|autocomplete|spellcheck|data-[a-z-]+|hidden|open)$/;

export function h(tag, attrs = null, ...children) {
  const el = document.createElement(tag);
  if (attrs) {
    if (attrs.class)
      el.className = attrs.class;
    if (attrs.title)
      el.title = attrs.title;
    if (attrs.role)
      el.setAttribute("role", attrs.role);
    if (attrs.ariaLabel)
      el.setAttribute("aria-label", attrs.ariaLabel);
    if (attrs.attrs) {
      for (const [k, v] of Object.entries(attrs.attrs)) {
        if (v === null || v === undefined || v === false || !SAFE_ATTRS.test(k))
          continue;
        el.setAttribute(k, v === true ? "" : String(v));
      }
    }
    if (el instanceof HTMLInputElement) {
      if (attrs.type)
        el.type = attrs.type;
      if (attrs.placeholder)
        el.placeholder = attrs.placeholder;
      if (attrs.value !== undefined)
        el.value = attrs.value;
      if (attrs.checked !== undefined)
        el.checked = attrs.checked;
    }
    if (el instanceof HTMLButtonElement) {
      el.type = "button";
      if (attrs.disabled)
        el.disabled = true;
    }
    // Form controls (FSIP Studio): name, limits and state as properties.
    if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
      if (attrs.name)
        el.name = attrs.name;
      if (attrs.disabled)
        el.disabled = true;
    }
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      if (attrs.readOnly)
        el.readOnly = true;
      if (attrs.maxLength)
        el.maxLength = attrs.maxLength;
      if (attrs.autocomplete)
        el.setAttribute("autocomplete", attrs.autocomplete);
    }
    if (el instanceof HTMLInputElement) {
      if (attrs.min !== undefined)
        el.min = attrs.min;
      if (attrs.max !== undefined)
        el.max = attrs.max;
    }
    if (el instanceof HTMLOptionElement && attrs.value !== undefined)
      el.value = attrs.value;
    if (attrs.hidden)
      el.hidden = true;
    if (attrs.onSubmit)
      el.addEventListener("submit", attrs.onSubmit);
    if (attrs.onClick)
      el.addEventListener("click", attrs.onClick);
    if (attrs.onInput)
      el.addEventListener("input", attrs.onInput);
    if (attrs.onChange)
      el.addEventListener("change", attrs.onChange);
    if (attrs.onKeydown)
      el.addEventListener("keydown", attrs.onKeydown);
    if (attrs.on) {
      for (const [ev, f] of Object.entries(attrs.on))
        el.addEventListener(ev, f);
    }
  }
  append(el, children);
  return el;
}

export function append(el, children) {
  for (const c of children) {
    if (c === null || c === undefined || c === false)
      continue;
    el.appendChild(typeof c === "string" || typeof c === "number" ? document.createTextNode(String(c)) : c);
  }
}

export function clear(el) {
  while (el.firstChild)
    el.removeChild(el.firstChild);
}

/// Sets an image only from a verified data: URL (from the core, hash verified, no SVG).
export function setImage(img, dataUrl, alt) {
  if (/^data:image\/(png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+$/.test(dataUrl)) {
    img.src = dataUrl;
  }
  img.alt = alt;
}

const SVG_NS = "http://www.w3.org/2000/svg";

/// Symbol from our own sprite `shared/icons/sprite.svg` (fixed names, no server text).
export function svgIcon(name, cls = "ico") {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", cls);
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  const use = document.createElementNS(SVG_NS, "use");
  if (/^[a-z-]+$/.test(name))
    use.setAttribute("href", `shared/icons/sprite.svg#${name}`);
  svg.appendChild(use);
  return svg;
}

const HEX6 = /^#[0-9a-f]{6}$/i;

/// Sets the accent color of a region – only verified `#rrggbb` values, only via CSSOM.
/// `--accent-far` is the counter color to the text (dark with white text, light with
/// black text); gradients only darken or lighten with it so text stays readable.
export function setAccent(el, accent) {
  if (!accent || !HEX6.test(accent.color) || !HEX6.test(accent.text)) {
    el.style.removeProperty("--accent");
    el.style.removeProperty("--on-accent");
    el.style.removeProperty("--accent-far");
    el.classList.remove("accented");
    return;
  }
  el.style.setProperty("--accent", accent.color);
  el.style.setProperty("--on-accent", accent.text);
  el.style.setProperty("--accent-far", accent.text.toLowerCase() === "#ffffff" ? "#0b0e1a" : "#ffffff");
  el.classList.add("accented");
}

/// Checks a color value (`#rrggbb`).
export function isHex(v) {
  return typeof v === "string" && HEX6.test(v);
}

/// Sets a verified color as a CSS variable (only `#rrggbb`).
export function setColorVar(el, name, value) {
  if (/^--[a-z0-9-]+$/.test(name) && isHex(value))
    el.style.setProperty(name, value);
}

/// SVG element with fixed attributes (only numbers/fixed names, never server data).
export function svgEl(tag, attrs = {}, ...children) {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs))
    el.setAttribute(k, String(v));
  children.forEach((c) => el.appendChild(c));
  return el;
}
