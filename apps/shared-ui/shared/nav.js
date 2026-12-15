let current = { page: "library" };
/** Direction of the last change: "forward" (go) or "back". */
let dir = "forward";
const listeners = [];
const history = [];
export function go(r) {
  dir = "forward";
  history.push(current);
  current = r;
  listeners.forEach((l) => l(r));
}
export function back() {
  const prev = history.pop();
  if (prev) {
    dir = "back";
    current = prev;
    listeners.forEach((l) => l(prev));
  }
}
export function route() {
  return current;
}
export function onRoute(l) {
  listeners.push(l);
}
export function canGoBack() {
  return history.length > 0;
}
export function direction() {
  return dir;
}
