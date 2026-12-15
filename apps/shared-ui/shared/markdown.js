// Simple inline Markdown from server data, safe as DOM nodes: `code`, **bold**,
// *italic*, [text](https://…). No innerHTML – text only goes into text nodes.
// The UI never opens links itself: `onLink(url, label)` decides (confirmation,
// then core → system browser, https only).

const MAX_DEPTH = 4;
const LINK = /^\[([^\[\]\n]{1,300})\]\((https?:\/\/[^\s()<>]{1,2000})\)/;
const ESCAPABLE = /[\\`*_\[\]()#+\-.!]/;

/**
 * @param {string} s
 * @param {{ onLink?: (url: string, label: string) => void }} [opts]
 * @returns {Node[]}
 */
export function inline(s, opts = {}) {
  return parse(String(s ?? ""), opts, 0);
}

/** Inline Markdown as plain text (cards, tooltips): markup characters removed. */
export function plain(s) {
  const out = [];
  const walk = (nodes) => nodes.forEach((n) => (n.nodeType === Node.TEXT_NODE ? out.push(n.textContent ?? "") : walk([...n.childNodes])));
  walk(inline(s));
  return out.join("");
}

function parse(s, opts, depth) {
  /** @type {Node[]} */
  const out = [];
  let text = "";
  const flush = () => {
    if (text)
      out.push(document.createTextNode(text));
    text = "";
  };
  let i = 0;
  while (i < s.length) {
    const c = s[i];
    if (c === "\\" && i + 1 < s.length && ESCAPABLE.test(s[i + 1])) {
      text += s[i + 1];
      i += 2;
      continue;
    }
    if (c === "`") {
      const end = s.indexOf("`", i + 1);
      if (end > i + 1) {
        flush();
        const code = document.createElement("code");
        code.textContent = s.slice(i + 1, end);
        out.push(code);
        i = end + 1;
        continue;
      }
    }
    if (depth < MAX_DEPTH && s.startsWith("**", i) && !/\s/.test(s[i + 2] ?? " ")) {
      const end = closing(s, i + 2, "**");
      if (end > i + 2) {
        flush();
        out.push(wrap("strong", parse(s.slice(i + 2, end), opts, depth + 1)));
        i = end + 2;
        continue;
      }
    }
    if (depth < MAX_DEPTH && c === "*" && s[i + 1] !== "*" && !/\s/.test(s[i + 1] ?? " ")) {
      const end = closing(s, i + 1, "*");
      if (end > i + 1) {
        flush();
        out.push(wrap("em", parse(s.slice(i + 1, end), opts, depth + 1)));
        i = end + 1;
        continue;
      }
    }
    if (c === "[") {
      const m = LINK.exec(s.slice(i));
      if (m) {
        flush();
        out.push(link(m[1], m[2], opts, depth));
        i += m[0].length;
        continue;
      }
    }
    text += c;
    i++;
  }
  flush();
  return out;
}

/** Position of the closing character (not after whitespace, not doubled for `*`). */
function closing(s, from, mark) {
  let j = s.indexOf(mark, from);
  while (j !== -1) {
    const before = s[j - 1];
    const doubled = mark === "*" && (s[j + 1] === "*" || before === "*");
    if (before && !/\s/.test(before) && !doubled)
      return j;
    j = s.indexOf(mark, j + mark.length);
  }
  return -1;
}

function wrap(tag, children) {
  const el = document.createElement(tag);
  children.forEach((ch) => el.appendChild(ch));
  return el;
}

function link(label, url, opts, depth) {
  const children = parse(label, {}, depth + 1);
  if (!url.startsWith("https://") || !opts.onLink) {
    // Only https is linked; otherwise the text stays visible with its address.
    const span = wrap("span", children);
    span.appendChild(document.createTextNode(` (${url})`));
    return span;
  }
  const b = document.createElement("button");
  b.type = "button";
  b.className = "link-inline";
  b.title = url;
  children.forEach((ch) => b.appendChild(ch));
  const onLink = opts.onLink;
  b.addEventListener("click", () => onLink(url, label));
  return b;
}
