// Text of a plan step: title and one detail line from the step's data.
import { has, t } from "../shared/i18n/index.js";
import { list } from "../shared/format.js";

/** @returns {{ title: string, detail: string }} */
export function stepText(s) {
  const k = `setup.step.${s.kind}`;
  const p = { ...s };
  if (Array.isArray(s.ports))
    p.ports = list(s.ports);
  if (s.sha256)
    p.sha = `${s.sha256.slice(0, 12)}…`;
  let title = has(k) ? t(k, p) : s.kind;
  let detail = has(`${k}Detail`) ? t(`${k}Detail`, p) : "";
  switch (s.kind) {
    case "create_dirs":
      detail = list(s.dirs);
      break;
    case "write_config":
      if (s.keep)
        title = t("setup.step.write_configKeep");
      detail = s.path;
      break;
    case "install_key":
      detail = s.path;
      break;
    case "upgrade_config":
      detail = t("setup.step.upgrade_configDetail", { path: s.path });
      break;
    case "start_service":
      if (s.restart)
        title = t("setup.step.start_serviceRestart");
      break;
    case "harden_ssh":
      detail = [s.password ? t("setup.step.harden_sshPassword") : "", s.root ? t("setup.step.harden_sshRoot") : "", s.file].filter(Boolean).join(" ");
      break;
    case "remove_web":
    case "remove_files":
      detail = list(s.files ?? s.paths ?? []);
      break;
    case "remove_data":
      detail = s.path;
      break;
    default:
      break;
  }
  return { title, detail };
}
