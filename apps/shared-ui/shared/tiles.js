// Status badge and item tile (image from the host or a generated monogram tile).
import { h, setImage } from "./dom.js";
import { tile, tileImage } from "./art.js";
import { asset } from "./host.js";

/** Badge with text; `kind` is plain, muted, ok, warn, danger or info. */
export function badge(text, kind = "plain") {
  return h("span", { class: `badge badge-${kind}` }, text);
}

const iconCache = new Map();

/**
 * Item tile: monogram at once, the verified icon as soon as it is loaded.
 * @param {{ serverId: string, hash?: string, name: string, color?: string | null, size?: string, kind?: string }} o
 */
export function itemTile(o) {
  const el = tile({ name: o.name, color: o.color, size: o.size, kind: o.kind });
  if (!o.hash)
    return el;
  const key = o.serverId + o.hash;
  const show = (url) => {
    const img = h("img");
    setImage(img, url, "");
    tileImage(el, img);
  };
  const cached = iconCache.get(key);
  if (cached)
    show(cached);
  else
    asset(o.serverId, o.hash).then((url) => {
      iconCache.set(key, url);
      show(url);
    }, () => undefined);
  return el;
}
