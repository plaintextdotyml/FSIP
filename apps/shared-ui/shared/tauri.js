// Bridge to the Tauri runtime. Tauri provides `window.__TAURI__` itself
// (app.withGlobalTauri in tauri.conf.json): no npm package, no build step.
const tauri = window.__TAURI__;
if (!tauri) {
  throw new Error("Tauri runtime missing: this UI runs only inside an FSIP app.");
}

/** Calls a command of the Rust core. */
export const invoke = (cmd, args) => tauri.core.invoke(cmd, args);

/** Listens to an event of the Rust core. */
export const listen = (event, handler) => tauri.event.listen(event, handler);
