// "Set up for the cloud": eight steps after docs/server-operations.md section 6
// (object storage, CDN, Postgres/Redis, Kubernetes with the Helm chart, secrets,
// DNS and TLS, pairing and publishing, a test from the client's side). Each step can
// be ticked off; values come from the store; "Check" tests the result from outside
// where that is possible. Provider names are examples only.
import { api } from "../api.js";
import { clear, h, svgIcon } from "../shared/dom.js";
import { t } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { tip } from "../shared/tip.js";
import { busy, button, check, field, input, pageHead } from "../form.js";
import { copyText, fail, toast } from "../ui.js";

const STEPS = ["storage", "cdn", "state", "cluster", "secrets", "dns", "pair", "client"];
/** Steps with an automatic check. */
const CHECKS = new Set(["storage", "cdn", "cluster", "secrets", "dns", "pair", "client"]);
/** Inputs per step: [value key, label key, placeholder]. */
const INPUTS = {
  storage: [["s3_endpoint", "https://s3.eu-central-1.amazonaws.com"], ["s3_region", "eu-central-1"], ["bucket", "my-store"], ["presigned_url", "https://…"]],
  cdn: [["cdn_url", "https://cdn.example.de/fsip/chunks"]],
  cluster: [["release", "store"], ["ingress_class", "nginx"], ["readyz_url", "http://127.0.0.1:9090/readyz"]],
  dns: [["lb_address", "203.0.113.10"]],
};

/** Code block with a copy button. */
function code(text, action) {
  return h("div", { class: "code-block" }, h("pre", { class: "mono" }, text),
    button(t("copy.copy"), action, () => copyText(text), "quiet sm", "copy"));
}

function commands(step, v) {
  const d = v.domain;
  const rel = v.guide.values.release || "store";
  const bucket = v.guide.values.bucket || "my-store";
  switch (step) {
    case "storage":
      return code(`# ${t("cloud.cmd.example")}\naws s3api create-bucket --bucket ${bucket} --region ${v.guide.values.s3_region || "eu-central-1"} \\\n  --create-bucket-configuration LocationConstraint=${v.guide.values.s3_region || "eu-central-1"}\naws s3 presign s3://${bucket}/fsip-check.txt --expires-in 600`, "copy-storage");
    case "cdn":
      return h("div", null, code(v.endpoints_toml, "copy-endpoints"), h("p", { class: "text-s text-muted" }, t("cloud.cdn.toml")));
    case "state":
      return code(`postgres://fsip:<password>@<postgres-host>:5432/fsip?sslmode=require\nredis://:<password>@<redis-host>:6379/0`, "copy-state");
    case "cluster":
      return h("div", null,
        code(`helm install ${rel} deploy/helm/fsip-server -f values.yaml\nkubectl rollout status deploy/${rel}-fsip-server\nkubectl port-forward deploy/${rel}-fsip-server 9090:9090`, "copy-helm"),
        h("div", { class: "form-actions" },
          button(t("cloud.saveValues"), "save-values", async () => {
            const dir = await api.pickFolder(null);
            if (!dir)
              return;
            try {
              const path = await api.cloudWriteValues(dir);
              toast(t("cloud.valuesSaved"), "ok", path);
            }
            catch (e) {
              fail(e);
            }
          }, "", "downloads"),
          button(t("cloud.copyValues"), "copy-values", () => copyText(v.values_yaml), "quiet", "copy")),
        h("details", null, h("summary", null, t("cloud.showValues")), h("pre", { class: "mono code-block-pre" }, v.values_yaml)));
    case "secrets":
      return code(`od -An -tx1 -N32 /dev/urandom | tr -d ' \\n' > timestamp-key\n${v.guide.values.accounts ? "fsip keys export --role entitlements --plain --out entitlements-key\n" : ""}kubectl create secret generic fsip --from-file=timestamp-key \\\n  --from-file=postgres-url --from-file=redis-url \\\n  --from-file=s3-access-key-id --from-file=s3-secret-access-key${v.guide.values.accounts ? " \\\n  --from-file=entitlements-key" : ""}`, "copy-secrets");
    case "dns":
      return code(`${d}.  300  IN  A  ${v.guide.values.lb_address || "<ingress address>"}`, "copy-dns");
    case "pair":
      return code(`kubectl exec deploy/${rel}-fsip-server -- fsip-serverd admin pair --role owner`, "copy-pair");
    case "client":
      return code(`https://${d}`, "copy-address");
    default:
      return null;
  }
}

function resultLine(r) {
  if (!r)
    return null;
  return h("p", { class: `cloud-result text-s ${r.ok ? "text-ok" : "text-danger"}`, attrs: { role: "status" } },
    svgIcon(r.ok ? "check" : "warning"), " ", t(`cloud.r.${r.code}`), r.detail ? h("span", { class: "mono text-xs" }, ` ${r.detail}`) : null);
}

export async function cloudPage(root, app) {
  const body = h("div", { class: "cloud" });
  root.append(
    h("div", { class: "page-tools" }, h("button", { class: "btn btn-quiet back", onClick: () => go({ page: "store", tab: "server" }) }, svgIcon("back"), t("store.tab.server"))),
    pageHead(t("cloud.title"), null), body);
  root.querySelector(".page-head h1")?.append(" ", tip(t("cloud.intro")));
  let v;
  const save = async () => {
    try {
      v = await api.cloudSave(v.guide);
    }
    catch (e) {
      fail(e);
    }
  };
  const paint = () => {
    clear(body);
    const done = STEPS.filter((s) => v.guide.steps[s]?.done).length;
    const firstOpen = STEPS.find((x) => !v.guide.steps[x]?.done);
    body.append(
      h("dl", { class: "kv cloud-facts" },
        h("dt", null, t("cloud.domain")), h("dd", { class: "mono" }, v.domain),
        h("dt", null, t("overview.serverId")), h("dd", { class: "mono" }, v.server_id),
        h("dt", null, t("cloud.progress")), h("dd", null, t("cloud.progressN", { done, total: STEPS.length }))));
    const list = h("ol", { class: "cloud-steps" });
    STEPS.forEach((step, i) => {
      const st = v.guide.steps[step] ?? { done: false, check: null };
      const tick = check(`done_${step}`, t("cloud.markDone"), st.done, "");
      tick.querySelector("input")?.addEventListener("change", async (e) => {
        v.guide.steps[step] = { ...st, done: /** @type {HTMLInputElement} */ (e.target).checked };
        await save();
        paint();
      });
      const inputs = (INPUTS[step] ?? []).map(([key, ph]) => {
        const el = input(key, v.guide.values[key] ?? "", { placeholder: ph, class: "input mono" });
        el.addEventListener("change", async () => {
          v.guide.values[key] = el.value.trim();
          await save();
          paint();
        });
        return field(t(`cloud.f.${key}`), el, t(`cloud.f.${key}.hint`));
      });
      if (step === "secrets") {
        const acc = check("accounts", t("cloud.f.accounts"), v.guide.values.accounts, t("cloud.f.accounts.hint"));
        acc.querySelector("input")?.addEventListener("change", async (e) => {
          v.guide.values.accounts = /** @type {HTMLInputElement} */ (e.target).checked;
          await save();
          paint();
        });
        inputs.push(acc);
      }
      const checkBtn = CHECKS.has(step) ? button(t("cloud.check"), `cloud-check-${step}`, () => busy(checkBtn, async () => {
        try {
          const r = await api.cloudCheck(step);
          v = await api.cloudGuide();
          paint();
          toast(t(`cloud.r.${r.code}`), r.ok ? "ok" : "error");
        }
        catch (e) {
          fail(e);
        }
      }), "sm", "refresh") : null;
      const failed = st.check && !st.check.ok;
      list.append(h("li", { class: `cloud-step${st.done ? " is-done" : ""}`, attrs: { "data-step": step } }, h("details", { attrs: { open: step === firstOpen || failed ? "" : null } },
        h("summary", { class: "cloud-step-head" }, h("span", { class: "cloud-num" }, st.done ? svgIcon("check") : String(i + 1)), h("span", { class: "cloud-step-title" }, t(`cloud.s.${step}`)),
          failed ? h("span", { class: "badge badge-danger" }, t("cloud.failed")) : st.done ? h("span", { class: "badge badge-ok" }, t("cloud.done")) : null),
        h("div", { class: "cloud-step-body" },
        h("p", { class: "text-s" }, t(`cloud.s.${step}.text`), " ", tip(t(`cloud.s.${step}.providers`))),
        inputs.length ? h("div", { class: "form-grid" }, ...inputs) : null,
        commands(step, v),
        step === "pair" ? h("div", { class: "form-actions" }, button(t("cloud.pairGo"), "go-pair", () => go({ page: "store", tab: "server" }), "", "key"), button(t("overview.publish"), "go-publish", () => go({ page: "publish" }), "", "update")) : null,
        h("div", { class: "cloud-check" }, checkBtn, resultLine(st.check), h("span", { class: "grow" }), tick)))));
    });
    body.append(list);
  };
  try {
    v = await api.cloudGuide();
    paint();
  }
  catch (e) {
    fail(e);
  }
}
