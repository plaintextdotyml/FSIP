// Download state per item for the store and product pages: the last DownloadsView
// from the core (event "core:downloads"), looked up by server and item.
/** @type {any} */
let last = null;
const listeners = new Set();

/** Stores a new DownloadsView and tells all listeners. */
export function setJobs(v) {
  last = v;
  for (const f of [...listeners])
    f(v);
}

/** Open job (not done, failed or cancelled) of an item, or null. */
export function jobFor(serverId, itemId) {
  return last?.jobs?.find((j) => j.server_id === serverId && j.item_id === itemId && !["done", "canceled", "failed"].includes(j.state)) ?? null;
}

/** Calls `f` on every change while `el` is in the document. */
export function onJobs(el, f) {
  const g = (v) => {
    if (!document.contains(el)) {
      listeners.delete(g);
      return;
    }
    f(v);
  };
  listeners.add(g);
}

/** Phase of a job for the UI: queued, downloading, paused, installing, waiting, pausing, cancelling. */
export function phase(j) {
  if (j.stopping === "pause")
    return "pausing";
  if (j.stopping === "cancel")
    return "cancelling";
  if (j.state === "active")
    return "downloading";
  if (["verifying", "applying", "ready"].includes(j.state))
    return "installing";
  if (j.state === "paused")
    return "paused";
  if (j.state === "waiting")
    return "waiting";
  return "queued";
}

/** Percent done, or null when unknown. */
export function jobPercent(j) {
  return j.bytes_total ? Math.min(100, (j.bytes_done / j.bytes_total) * 100) : null;
}
