// What shared modules need from the app they run in: loading verified images
// and opening external links. Each app sets this once at start (`setHost`).
// Without a host, images stay empty and links do nothing.

/** @type {{ asset: (serverId: string, hash: string) => Promise<string>, openLink: (url: string) => void }} */
let impl = {
  asset: () => Promise.reject(new Error("no asset loader")),
  openLink: () => undefined,
};

/** Sets the app's implementations. */
export function setHost(h) {
  impl = { ...impl, ...h };
}

/** Image as a checked `data:` URL. */
export function asset(serverId, hash) {
  return impl.asset(serverId, hash);
}

/** Opens an external link (the app confirms first). */
export function openLink(url) {
  impl.openLink(url);
}
