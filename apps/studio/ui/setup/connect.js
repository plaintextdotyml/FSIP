// Step 1: where the server is and how to sign in. Keys from ~/.ssh and the
// ssh-agent come first; passwords go straight to the core and the fields are
// cleared afterwards.
import { api } from "../api.js";
import { clear, h } from "../shared/dom.js";
import { t, tn } from "../shared/i18n/index.js";
import { go } from "../shared/nav.js";
import { busy, button, field, input, read, select } from "../form.js";
import { fail } from "../ui.js";
import { note, segmented } from "./common.js";
import { goStep, setupHead, wiz } from "./state.js";

const OTHER = "__other";

export async function connectStep(root, app) {
  root.append(...setupHead("connect"));
  const body = h("div", { class: "wizard-body" });
  root.appendChild(body);
  if (!wiz.localAuth)
    wiz.localAuth = await api.setupLocalAuth().catch(() => ({ keys: [], agent: false, agent_keys: 0 }));
  const memo = await api.setupMemo().catch(() => null);
  const la = wiz.localAuth;
  const f = wiz.form;
  const defaultAuth = f.auth ?? (la.keys.length ? "key" : la.agent && la.agent_keys ? "agent" : "password");
  const authBox = h("div", { class: "auth-box" });
  const sudoBox = h("div");
  const form = h("form", { class: "form-grid", onSubmit: (e) => e.preventDefault() },
    field(t("setup.host"), input("ssh_host", f.host ?? memo?.host ?? "", { placeholder: "203.0.113.7", autocomplete: "off", spellcheck: "false" }), t("setup.hostHint")),
    field(t("setup.port"), input("ssh_port", String(f.port ?? memo?.port ?? 22), { type: "number", min: "1", max: "65535", class: "input input-num" })),
    field(t("setup.user"), input("ssh_user", f.user ?? memo?.user ?? "root", { autocomplete: "off", spellcheck: "false" }), t("setup.userHint")),
    h("div", { class: "field field-wide" }, h("span", { class: "field-label" }, t("setup.auth")),
      segmented("ssh_auth", [["key", t("setup.auth.key")], ["agent", t("setup.auth.agent")], ["password", t("setup.auth.password")]], defaultAuth, paintAuth, t("setup.auth"))),
    authBox, sudoBox);
  const userIn = form.querySelector("[name=ssh_user]");

  function paintAuth(kind) {
    clear(authBox);
    authBox.className = "field-wide auth-box";
    if (kind === "key") {
      if (!la.keys.length) {
        authBox.append(note("info", t("setup.noKeys")), field(t("setup.keyPath"), input("ssh_key_path", f.keyPath ?? "", { placeholder: "~/.ssh/id_ed25519", spellcheck: "false" }), t("setup.keyPathHint")));
        return;
      }
      const opts = la.keys.map((k) => [k.path, `${k.path}  (${k.algorithm}${k.comment ? ", " + k.comment : ""})`]);
      opts.push([OTHER, t("setup.keyOther")]);
      const sel = select("ssh_key", opts, f.keyPath && la.keys.some((k) => k.path === f.keyPath) ? f.keyPath : la.keys[0].path);
      const extra = h("div", { class: "form-grid" });
      const paintKey = () => {
        clear(extra);
        const k = la.keys.find((x) => x.path === sel.value);
        if (sel.value === OTHER)
          extra.append(field(t("setup.keyPath"), input("ssh_key_path", "", { placeholder: "~/.ssh/id_ed25519", spellcheck: "false" }), t("setup.keyPathHint")),
            field(t("setup.keyPass"), input("ssh_key_pass", "", { type: "password", autocomplete: "off" })));
        else if (k?.encrypted)
          extra.append(field(t("setup.keyPass"), input("ssh_key_pass", "", { type: "password", autocomplete: "off" }), t("setup.keyPassHint")));
        if (k?.fingerprint)
          extra.append(h("p", { class: "text-muted text-xs mono field-wide" }, k.fingerprint));
      };
      sel.addEventListener("change", paintKey);
      authBox.append(field(t("setup.key"), sel), extra);
      paintKey();
    }
    else if (kind === "agent") {
      authBox.append(la.agent ? note("info", tn("setup.agentKeys", la.agent_keys)) : note("warn", t("setup.agentNone")));
    }
    else {
      authBox.append(field(t("setup.password"), input("ssh_password", "", { type: "password", autocomplete: "off" })));
    }
  }

  function paintSudo() {
    clear(sudoBox);
    sudoBox.className = "field-wide";
    if (userIn instanceof HTMLInputElement && userIn.value.trim() !== "root")
      sudoBox.append(field(t("setup.sudo"), input("ssh_sudo", "", { type: "password", autocomplete: "off" }), t("setup.sudoHint")));
  }
  userIn?.addEventListener("input", paintSudo);
  paintAuth(defaultAuth);
  paintSudo();

  const connect = button(t("setup.connect"), "setup-connect", async () => {
    const v = read(form);
    const keyPath = v.ssh_key && v.ssh_key !== OTHER ? v.ssh_key : (v.ssh_key_path ?? "");
    Object.assign(wiz.form, { host: v.ssh_host.trim(), port: Number(v.ssh_port || 22), user: v.ssh_user.trim(), auth: v.ssh_auth, keyPath });
    const req = {
      host: wiz.form.host, port: wiz.form.port, user: wiz.form.user, auth: v.ssh_auth, key_path: keyPath,
      key_passphrase: v.ssh_key_pass || null, password: v.ssh_password || null, sudo_password: v.ssh_sudo || null,
      // The read-only check over SSH uses the session of “Update server program”.
      purpose: wiz.purpose === "diagnose" ? "update" : wiz.purpose,
    };
    // Secrets leave the page now; the fields are emptied.
    form.querySelectorAll("input[type=password]").forEach((el) => {
      if (el instanceof HTMLInputElement)
        el.value = "";
    });
    await busy(connect, async () => {
      try {
        wiz.hostKey = await api.setupConnect(req);
        wiz.hostConfirmed = false;
        wiz.survey = null;
        goStep("check");
      }
      catch (e) {
        fail(e, form);
        if (String(e?.code ?? "").startsWith("setup_host_key_changed"))
          hostKeyChanged(body, e);
      }
    });
  }, "primary", "servers");
  const cancel = button(t("common.back"), "setup-back", async () => {
    await api.setupCancel().catch(() => undefined);
    go(wiz.from === "create" ? { page: "create", step: 2 } : { page: "store", tab: "server" });
  });
  body.append(form, note("info", t("setup.secretsNote")), h("div", { class: "form-actions" }, cancel, connect));
  void app;
}

/** Hard stop: the fingerprint differs from a known one. */
function hostKeyChanged(body, e) {
  body.querySelector(".blocker")?.remove();
  const p = e.params ?? {};
  body.prepend(h("div", { class: "blocker blocker-danger", role: "alert" },
    h("div", { class: "blocker-head" }, h("h2", null, t("err.setup_host_key_changed"))),
    h("p", { class: "blocker-lead" }, t("err.setup_host_key_changed.fix", p))));
}
