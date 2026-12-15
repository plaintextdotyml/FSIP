//! The scripts of the steps (run with administrator rights).
//!
//! Every script is **idempotent**: what is already right stays, and the script
//! reports `@noop`. Every change first reports how to undo it
//! (`@undo …`, see [`crate::run::journal`]); changed files are first backed up
//! with a timestamp (`backup`). All values are inserted via [`quote`].

use super::layout::Layout;
use crate::shell::quote;

/// Common prologue: strict shell, helper functions for the journal.
pub fn prelude(tmp: &str, stamp: &str) -> String {
    format!(
        "set -eu\numask 022\nexport LC_ALL=C\nFSIP_TMP={}\nSTAMP={}\n{}",
        quote(tmp),
        quote(stamp),
        r#"undo() { printf '@undo'; for a in "$@"; do printf '\t%s' "$a"; done; printf '\n'; }
note() { printf '@note\t%s\n' "$*"; }
backup() {
  b="$1.fsip-backup-$STAMP"
  [ -e "$b" ] && b="$b-$$"
  cp -p "$1" "$b"
  undo restore_file "$1" "$b"
  note "backup $b"
}
sha() { sha256sum "$1" | cut -d' ' -f1; }
"#
    )
}

/// System user for the service.
pub fn create_user(l: &Layout) -> String {
    let u = quote(&l.user);
    format!(
        "if id -u {u} >/dev/null 2>&1; then echo @noop; else\n\
         \x20 nologin=$(command -v nologin || echo /usr/sbin/nologin)\n\
         \x20 useradd --system --no-create-home --home-dir {home} --shell \"$nologin\" {u}\n\
         \x20 undo remove_user {u}\n\
         fi\n",
        home = quote(&l.data),
    )
}

/// Folder with owner and permissions.
pub fn create_dirs(l: &Layout) -> String {
    let u = &l.user;
    format!(
        "changed=\n\
         mk() {{ if [ -d \"$1\" ]; then :; else mkdir -p \"$1\"; undo remove_dir \"$1\"; changed=1; fi; chown \"$2\" \"$1\"; chmod \"$3\" \"$1\"; }}\n\
         mk {etc} {ru} 0750\n\
         mk {data} {uu} 0750\n\
         mk {store} {uu} 0755\n\
         [ -n \"$changed\" ] || echo @noop\n",
        etc = quote(&l.etc),
        data = quote(&l.data),
        store = quote(&l.store),
        ru = quote(&format!("root:{u}")),
        uu = quote(&format!("{u}:{u}")),
    )
}

/// Install the program from the upload; check SHA-256 before and after.
pub fn install_program(l: &Layout, sha256: &str) -> String {
    format!(
        "src=\"$FSIP_TMP/fsip-serverd\"\n\
         dst={bin}\n\
         want={sha}\n\
         got=$(sha \"$src\")\n\
         printf '@sha256\\t%s\\n' \"$got\"\n\
         [ \"$got\" = \"$want\" ] || {{ echo \"the uploaded program has checksum $got, expected $want\" >&2; exit 3; }}\n\
         if [ -f \"$dst\" ] && [ \"$(sha \"$dst\")\" = \"$want\" ]; then echo @noop; else\n\
         \x20 undo restart_if_active {svc}\n\
         \x20 if [ -f \"$dst\" ]; then backup \"$dst\"; else undo remove_file \"$dst\"; fi\n\
         \x20 mkdir -p \"$(dirname \"$dst\")\"\n\
         \x20 install -m 0755 \"$src\" \"$dst.fsip-new\"\n\
         \x20 mv -f \"$dst.fsip-new\" \"$dst\"\n\
         \x20 [ \"$(sha \"$dst\")\" = \"$want\" ] || {{ echo \"checksum after installing differs\" >&2; exit 3; }}\n\
         \x20 if command -v restorecon >/dev/null 2>&1; then restorecon \"$dst\" || true; fi\n\
         fi\n\
         \"$dst\" --version\n",
        bin = quote(&l.bin),
        sha = quote(sha256),
        svc = quote(&l.service),
    )
}

/// Write the configuration with `fsip-serverd setup` (or keep the existing one).
pub fn write_config(l: &Layout, setup_args: &[String], keep_existing: bool) -> String {
    let args: Vec<String> = setup_args.iter().map(|a| quote(a)).collect();
    format!(
        "cfg={cfg}\n\
         key={data}/timestamp.key\n\
         if [ -f \"$cfg\" ] && [ {keep} = 1 ]; then\n\
         \x20 note \"keeping the existing configuration\"\n\
         \x20 echo @noop\n\
         else\n\
         \x20 if [ -f \"$cfg\" ]; then backup \"$cfg\"; else undo remove_file \"$cfg\"; fi\n\
         \x20 [ -f \"$key\" ] || undo remove_file \"$key\"\n\
         \x20 {bin} setup --non-interactive --lang en --force --no-service {args} --config \"$cfg\" >/dev/null\n\
         fi\n\
         chown root:{user} \"$cfg\"\n\
         chmod 0640 \"$cfg\"\n\
         chown -R {user}:{user} {data}\n\
         {bin} service show --config \"$cfg\" >/dev/null\n",
        cfg = quote(&l.config),
        data = quote(&l.data),
        bin = quote(&l.bin),
        user = quote(&l.user),
        keep = u8::from(keep_existing),
        args = args.join(" "),
    )
}

/// Add new keys to an older version's configuration. `--check` exits with
/// 10 if something is missing; then backup (rollback via `undo`) and addition. Other
/// exit codes abort.
pub fn upgrade_config(l: &Layout) -> String {
    format!(
        "cfg={cfg}\n\
         rc=0\n\
         {bin} config-upgrade --check --config \"$cfg\" >/dev/null || rc=$?\n\
         if [ \"$rc\" = 0 ]; then echo @noop\n\
         elif [ \"$rc\" = 10 ]; then\n\
         \x20 backup \"$cfg\"\n\
         \x20 {bin} config-upgrade --config \"$cfg\"\n\
         \x20 chown root:{user} \"$cfg\"\n\
         \x20 chmod 0640 \"$cfg\"\n\
         else echo \"the configuration could not be checked (exit $rc)\" >&2; exit 3; fi\n",
        cfg = quote(&l.config),
        bin = quote(&l.bin),
        user = quote(&l.user),
    )
}

/// Store the `entitlements` role key (only with sign-in).
pub fn install_key(l: &Layout, name: &str) -> String {
    format!(
        "src=\"$FSIP_TMP\"/{n}\n\
         dst={etc}/{n}\n\
         if [ -f \"$dst\" ] && cmp -s \"$src\" \"$dst\"; then echo @noop; else\n\
         \x20 if [ -f \"$dst\" ]; then backup \"$dst\"; else undo remove_file \"$dst\"; fi\n\
         \x20 install -m 0640 \"$src\" \"$dst\"\n\
         \x20 chown root:{user} \"$dst\"\n\
         fi\n",
        n = quote(name),
        etc = quote(&l.etc),
        user = quote(&l.user),
    )
}

/// Write the systemd unit from `fsip-serverd service show` (hardened).
pub fn service_unit(l: &Layout) -> String {
    format!(
        "unit={unit}\n\
         new=\"$FSIP_TMP/unit\"\n\
         {bin} service show --config {cfg} > \"$new\"\n\
         if [ -f \"$unit\" ] && cmp -s \"$new\" \"$unit\"; then echo @noop; else\n\
         \x20 undo daemon_reload\n\
         \x20 if [ -f \"$unit\" ]; then backup \"$unit\"; else undo remove_file \"$unit\"; fi\n\
         \x20 mkdir -p \"$(dirname \"$unit\")\"\n\
         \x20 install -m 0644 \"$new\" \"$unit\"\n\
         \x20 systemctl daemon-reload\n\
         fi\n",
        unit = quote(&l.unit),
        bin = quote(&l.bin),
        cfg = quote(&l.config),
    )
}

/// Register Studio's admin key (as the service user so that the
/// database belongs to it). `undo` only if the data was not there before.
pub fn register_admin(
    l: &Layout,
    public_b64: &str,
    key_id: &str,
    name: &str,
    undo: bool,
) -> String {
    let undo_line = if undo {
        format!(
            "\x20 undo admin_remove {bin} {cfg} {user} {id}\n",
            bin = quote(&l.bin),
            cfg = quote(&l.config),
            user = quote(&l.user),
            id = quote(key_id)
        )
    } else {
        String::new()
    };
    format!(
        "as_user() {{ runuser -u {user} -- \"$@\"; }}\n\
         if as_user {bin} admin list --config {cfg} 2>/dev/null | grep -q {id}; then echo @noop; else\n\
         {undo_line}\
         \x20 as_user {bin} admin add --config {cfg} --key {key} --name {name} --role owner\n\
         fi\n",
        user = quote(&l.user),
        bin = quote(&l.bin),
        cfg = quote(&l.config),
        id = quote(key_id),
        key = quote(public_b64),
        name = quote(name),
    )
}

/// Start the service (or restart it so a new program runs) and wait
/// until it is ready: behind a web server via `fsip-serverd status` (probes on the
/// local port); with own TLS (`tls_port`) only until the port listens; the
/// server obtains the certificate on the first request, which Studio checks afterwards via
/// `admin@1`.
pub fn start_service(l: &Layout, tls_port: Option<u16>) -> String {
    let ready = match tls_port {
        Some(p) => format!(
            "systemctl is-active --quiet \"$svc\" && ss -H -ltn 'sport = :{p}' 2>/dev/null | grep -q LISTEN"
        ),
        None => format!(
            "{bin} status --config {cfg} >/dev/null 2>&1",
            bin = quote(&l.bin),
            cfg = quote(&l.config)
        ),
    };
    format!(
        "svc={svc}\n\
         if systemctl is-active --quiet \"$svc\"; then\n\
         \x20 systemctl restart \"$svc\"\n\
         else\n\
         \x20 undo disable_service \"$svc\"\n\
         \x20 systemctl enable --now \"$svc\"\n\
         fi\n\
         i=0\n\
         until {ready}; do\n\
         \x20 i=$((i+1))\n\
         \x20 if [ \"$i\" -ge 40 ]; then\n\
         \x20   echo \"fsip-serverd did not become ready within 40 seconds\" >&2\n\
         \x20   journalctl -u \"$svc\" -n 15 --no-pager >&2 2>/dev/null || true\n\
         \x20   exit 4\n\
         \x20 fi\n\
         \x20 sleep 1\n\
         done\n",
        svc = quote(&l.service),
    )
}

/// Read-only, for diagnostics in FSIP Studio ("Check over SSH…"): `fsip-serverd
/// check` as the service user (sees permissions like the service), contents of the
/// store folder, the last 50 lines of the log. Every section starts with
/// `@section\t<name>`.
pub fn diagnose(l: &Layout) -> String {
    format!(
        "printf '@section\\tcheck\\n'\n\
         if [ -x {bin} ]; then\n\
         \x20 if id -u {user} >/dev/null 2>&1 && command -v runuser >/dev/null 2>&1; then\n\
         \x20   runuser -u {user} -- {bin} check --config {cfg} 2>&1 || true\n\
         \x20 else\n\
         \x20   {bin} check --config {cfg} 2>&1 || true\n\
         \x20 fi\n\
         else\n\
         \x20 echo 'fsip-serverd is not installed'\n\
         fi\n\
         printf '@section\\tfolders\\n'\n\
         ls -la {data} {store} {store}/.well-known {store}/fsip/pub 2>&1 | head -n 80\n\
         printf '@section\\tconfig\\n'\n\
         grep -E '^(listen|public_url|static_dir|database|path|enabled|mode|trusted) *=' {cfg} 2>&1 || true\n\
         printf '@section\\tjournal\\n'\n\
         journalctl -u {svc} -n 50 --no-pager 2>&1 || true\n",
        bin = quote(&l.bin),
        cfg = quote(&l.config),
        user = quote(&l.user),
        data = quote(&l.data),
        store = quote(&l.store),
        svc = quote(&l.service),
    )
}

/// Splits the output of [`diagnose`] into sections.
pub fn diagnose_sections(out: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for line in out.lines() {
        if let Some(name) = line.strip_prefix("@section\t") {
            v.push((name.trim().to_owned(), String::new()));
        } else if let Some((_, text)) = v.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    v
}

/// Caddy: own file next to the Caddyfile, an `import` line, check, reload.
pub fn caddy(caddyfile: &str, site_file: &str, upload: &str) -> String {
    format!(
        "cf={cf}\n\
         site={site}\n\
         new=\"$FSIP_TMP\"/{up}\n\
         name=$(basename \"$site\")\n\
         changed=\n\
         chg() {{ if [ -z \"$changed\" ]; then undo reload caddy; changed=1; fi; }}\n\
         if [ -f \"$site\" ] && cmp -s \"$new\" \"$site\"; then :; else\n\
         \x20 chg\n\
         \x20 if [ -f \"$site\" ]; then backup \"$site\"; else undo remove_file \"$site\"; fi\n\
         \x20 install -m 0644 \"$new\" \"$site\"\n\
         fi\n\
         if grep -qE \"^[[:space:]]*import[[:space:]]+($site|$name)[[:space:]]*$\" \"$cf\"; then :; else\n\
         \x20 chg\n\
         \x20 backup \"$cf\"\n\
         \x20 printf '\\n# FSIP store (added by FSIP Studio)\\nimport %s\\n' \"$name\" >> \"$cf\"\n\
         fi\n\
         if [ -z \"$changed\" ]; then echo @noop; exit 0; fi\n\
         if ! out=$(caddy validate --config \"$cf\" --adapter caddyfile 2>&1); then\n\
         \x20 echo \"caddy validate rejected the new configuration:\" >&2\n\
         \x20 printf '%s\\n' \"$out\" | tail -n 8 >&2\n\
         \x20 exit 5\n\
         fi\n\
         note \"caddy validate: ok\"\n\
         systemctl reload caddy\n",
        cf = quote(caddyfile),
        site = quote(site_file),
        up = quote(upload),
    )
}

/// nginx: own file (on Debian in `sites-available` with a link in
/// `sites-enabled`), `nginx -t`, reload.
pub fn nginx(file: &str, enabled_link: Option<&str>, upload: &str) -> String {
    let link = match enabled_link {
        Some(l) => format!(
            "link={}\n\
             if [ -L \"$link\" ] || [ -e \"$link\" ]; then :; else chg; ln -s \"$f\" \"$link\"; undo remove_file \"$link\"; fi\n",
            quote(l)
        ),
        None => String::new(),
    };
    format!(
        "f={file}\n\
         new=\"$FSIP_TMP\"/{up}\n\
         changed=\n\
         chg() {{ if [ -z \"$changed\" ]; then undo reload nginx; changed=1; fi; }}\n\
         if [ -f \"$f\" ] && grep -q 'managed by Certbot' \"$f\"; then note \"certbot already manages $f\"; else\n\
         \x20 if [ -f \"$f\" ] && cmp -s \"$new\" \"$f\"; then :; else\n\
         \x20   chg\n\
         \x20   if [ -f \"$f\" ]; then backup \"$f\"; else undo remove_file \"$f\"; fi\n\
         \x20   install -m 0644 \"$new\" \"$f\"\n\
         \x20 fi\n\
         fi\n\
         {link}\
         if [ -z \"$changed\" ]; then echo @noop; exit 0; fi\n\
         if ! out=$(nginx -t 2>&1); then\n\
         \x20 echo \"nginx -t rejected the new configuration:\" >&2\n\
         \x20 printf '%s\\n' \"$out\" | tail -n 8 >&2\n\
         \x20 exit 5\n\
         fi\n\
         note \"nginx -t: ok\"\n\
         systemctl reload nginx\n",
        file = quote(file),
        up = quote(upload),
    )
}

/// Apache: own file, required modules, `apachectl configtest`, reload.
pub fn apache(file: &str, enabled_link: Option<&str>, unit: &str, upload: &str) -> String {
    let link = match enabled_link {
        Some(l) => format!(
            "link={}\n\
             if [ -L \"$link\" ] || [ -e \"$link\" ]; then :; else chg; ln -s \"$f\" \"$link\"; undo remove_file \"$link\"; fi\n",
            quote(l)
        ),
        None => String::new(),
    };
    format!(
        "f={file}\n\
         new=\"$FSIP_TMP\"/{up}\n\
         svc={unit}\n\
         changed=\n\
         chg() {{ if [ -z \"$changed\" ]; then undo reload \"$svc\"; changed=1; fi; }}\n\
         if command -v a2enmod >/dev/null 2>&1; then\n\
         \x20 for m in proxy proxy_http headers; do\n\
         \x20   if [ -e \"/etc/apache2/mods-enabled/$m.load\" ]; then :; else chg; a2enmod -q \"$m\" >/dev/null; undo apache_dismod \"$m\"; fi\n\
         \x20 done\n\
         fi\n\
         if [ -f \"$f\" ] && grep -q 'Certbot' \"$f\"; then note \"certbot already manages $f\"; else\n\
         \x20 if [ -f \"$f\" ] && cmp -s \"$new\" \"$f\"; then :; else\n\
         \x20   chg\n\
         \x20   if [ -f \"$f\" ]; then backup \"$f\"; else undo remove_file \"$f\"; fi\n\
         \x20   install -m 0644 \"$new\" \"$f\"\n\
         \x20 fi\n\
         fi\n\
         {link}\
         if [ -z \"$changed\" ]; then echo @noop; exit 0; fi\n\
         ctl=$(command -v apachectl || command -v apache2ctl)\n\
         if ! out=$(\"$ctl\" configtest 2>&1); then\n\
         \x20 echo \"apachectl configtest rejected the new configuration:\" >&2\n\
         \x20 printf '%s\\n' \"$out\" | tail -n 8 >&2\n\
         \x20 exit 5\n\
         fi\n\
         note \"apachectl configtest: ok\"\n\
         systemctl reload \"$svc\"\n",
        file = quote(file),
        up = quote(upload),
        unit = quote(unit),
    )
}

/// Install certbot (and the module for the web server).
pub fn install_certbot(pm: &str, plugin: &str) -> String {
    let pkg = format!("python3-certbot-{plugin}");
    match pm {
        "apt" => format!(
            "if command -v certbot >/dev/null 2>&1 && dpkg-query -W -f='${{Status}}' {pkg} 2>/dev/null | grep -q 'ok installed'; then echo @noop; exit 0; fi\n\
             DEBIAN_FRONTEND=noninteractive apt-get update -qq\n\
             DEBIAN_FRONTEND=noninteractive apt-get install -y -qq certbot {pkg} >/dev/null\n\
             note \"installed certbot and {pkg}\"\n",
            pkg = quote(&pkg)
        ),
        _ => format!(
            "if command -v certbot >/dev/null 2>&1; then echo @noop; exit 0; fi\n\
             {pm} install -y certbot {pkg} >/dev/null\n\
             note \"installed certbot\"\n",
            pm = quote(pm),
            pkg = quote(&pkg)
        ),
    }
}

/// Certificate via certbot (adds HTTPS to its own block, redirects HTTP).
pub fn certificate(domain: &str, plugin: &str, email: &str) -> String {
    let who = if email.is_empty() {
        "--register-unsafely-without-email".to_owned()
    } else {
        format!("--email {}", quote(email))
    };
    format!(
        "d={d}\n\
         if [ -d \"/etc/letsencrypt/live/$d\" ]; then note \"certificate for $d exists\"; fi\n\
         undo certbot_delete \"$d\"\n\
         certbot --{plugin} --non-interactive --agree-tos {who} --redirect --keep-until-expiring -d \"$d\"\n",
        d = quote(domain),
    )
}

/// Open ports in an active firewall.
pub fn open_firewall(tool: &str, ports: &[u16]) -> String {
    let list: Vec<String> = ports.iter().map(u16::to_string).collect();
    match tool {
        "ufw" => format!(
            "changed=\n\
             for p in {ps}; do\n\
             \x20 out=$(ufw allow \"$p/tcp\" 2>&1)\n\
             \x20 case \"$out\" in *Skipping*) ;; *) undo ufw_delete \"$p/tcp\"; changed=1 ;; esac\n\
             done\n\
             [ -n \"$changed\" ] || echo @noop\n",
            ps = list.join(" ")
        ),
        _ => format!(
            "changed=\n\
             for p in {ps}; do\n\
             \x20 if firewall-cmd --query-port=\"$p/tcp\" >/dev/null 2>&1; then :; else\n\
             \x20   firewall-cmd --permanent --add-port=\"$p/tcp\" >/dev/null\n\
             \x20   firewall-cmd --add-port=\"$p/tcp\" >/dev/null\n\
             \x20   undo firewalld_remove \"$p/tcp\"\n\
             \x20   changed=1\n\
             \x20 fi\n\
             done\n\
             [ -n \"$changed\" ] || echo @noop\n",
            ps = list.join(" ")
        ),
    }
}

/// Hardening: ufw only for SSH, HTTP and HTTPS.
pub fn harden_firewall(ssh_port: u16) -> String {
    format!(
        "for p in {ssh_port} 80 443; do\n\
         \x20 out=$(ufw allow \"$p/tcp\" 2>&1)\n\
         \x20 case \"$out\" in *Skipping*) ;; *) undo ufw_delete \"$p/tcp\" ;; esac\n\
         done\n\
         if ufw status | grep -q '^Status: active'; then :; else\n\
         \x20 undo ufw_disable\n\
         \x20 ufw default deny incoming >/dev/null\n\
         \x20 ufw default allow outgoing >/dev/null\n\
         \x20 ufw --force enable >/dev/null\n\
         fi\n\
         ufw status | grep -q '^Status: active'\n"
    )
}

/// Hardening: automatic security updates (apt).
pub fn auto_updates(l: &Layout) -> String {
    format!(
        "f={f}\n\
         if dpkg-query -W -f='${{Status}}' unattended-upgrades 2>/dev/null | grep -q 'ok installed'; then :; else\n\
         \x20 DEBIAN_FRONTEND=noninteractive apt-get update -qq\n\
         \x20 DEBIAN_FRONTEND=noninteractive apt-get install -y -qq unattended-upgrades >/dev/null\n\
         \x20 note \"installed unattended-upgrades\"\n\
         fi\n\
         want='APT::Periodic::Update-Package-Lists \"1\";\nAPT::Periodic::Unattended-Upgrade \"1\";'\n\
         if [ -f \"$f\" ] && [ \"$(cat \"$f\")\" = \"$want\" ]; then echo @noop; exit 0; fi\n\
         if [ -f \"$f\" ]; then backup \"$f\"; else undo remove_file \"$f\"; fi\n\
         printf '%s\\n' \"$want\" > \"$f\"\n",
        f = quote(&l.apt_auto)
    )
}

/// Hardening: SSH without password and/or without root (additional file, `sshd -t`, reload).
pub fn harden_ssh(l: &Layout, login_user: &str, password: bool, root: bool) -> String {
    let mut lines = String::new();
    if password {
        lines.push_str("PasswordAuthentication no\\nKbdInteractiveAuthentication no\\n");
    }
    if root {
        lines.push_str("PermitRootLogin no\\n");
    }
    format!(
        "f={f}\n\
         h=$(getent passwd {u} | cut -d: -f6)\n\
         if [ {pw} = 1 ] && ! [ -s \"$h/.ssh/authorized_keys\" ]; then\n\
         \x20 echo \"{u_plain} has no authorized_keys; password sign-in stays on\" >&2\n\
         \x20 exit 6\n\
         fi\n\
         new=\"$FSIP_TMP/sshd-hardening.conf\"\n\
         printf '# FSIP Studio hardening. Remove this file and reload ssh to undo.\\n{lines}' > \"$new\"\n\
         if [ -f \"$f\" ] && cmp -s \"$new\" \"$f\"; then echo @noop; exit 0; fi\n\
         undo reload_ssh\n\
         if [ -f \"$f\" ]; then backup \"$f\"; else undo remove_file \"$f\"; fi\n\
         mkdir -p \"$(dirname \"$f\")\"\n\
         install -m 0644 \"$new\" \"$f\"\n\
         if ! out=$(sshd -t 2>&1); then echo \"sshd -t rejected the change: $out\" >&2; exit 5; fi\n\
         systemctl reload ssh 2>/dev/null || systemctl reload sshd\n",
        f = quote(&l.sshd_dropin),
        u = quote(login_user),
        u_plain = login_user.replace(['"', '\'', '$', '`', '\\'], ""),
        pw = u8::from(password),
    )
}

/// Removal: withdraw the web server entry (check, reload).
pub fn remove_web(kind: &str, files: &[String], caddyfile: Option<&str>) -> String {
    let mut s = String::new();
    let unit = match kind {
        "caddy" => "caddy",
        "nginx" => "nginx",
        "apache2" => "apache2",
        _ => "httpd",
    };
    s.push_str(&format!(
        "changed=\nchg() {{ if [ -z \"$changed\" ]; then undo reload {}; changed=1; fi; }}\n",
        quote(unit)
    ));
    if let Some(cf) = caddyfile {
        s.push_str(&format!(
            "cf={cf}\n\
             if grep -qE '^[[:space:]]*import[[:space:]]+(.*/)?fsip[^[:space:]]*\\.caddy[[:space:]]*$' \"$cf\"; then\n\
             \x20 chg\n\
             \x20 backup \"$cf\"\n\
             \x20 sed -i -E '/^# FSIP store \\(added by FSIP Studio\\)$/d; /^[[:space:]]*import[[:space:]]+(.*\\/)?fsip[^[:space:]]*\\.caddy[[:space:]]*$/d' \"$cf\"\n\
             fi\n",
            cf = quote(cf)
        ));
    }
    for f in files {
        s.push_str(&format!(
            "f={f}\n\
             if [ -L \"$f\" ]; then chg; t=$(readlink \"$f\"); rm -f \"$f\"; undo symlink \"$t\" \"$f\";\n\
             elif [ -f \"$f\" ]; then chg; mv \"$f\" \"$f.fsip-removed-$STAMP\"; undo rename \"$f.fsip-removed-$STAMP\" \"$f\"; fi\n",
            f = quote(f)
        ));
    }
    let test = match kind {
        "caddy" => format!(
            "caddy validate --config {} --adapter caddyfile",
            quote(caddyfile.unwrap_or("/etc/caddy/Caddyfile"))
        ),
        "nginx" => "nginx -t".to_owned(),
        _ => "\"$(command -v apachectl || command -v apache2ctl)\" configtest".to_owned(),
    };
    s.push_str(&format!(
        "if [ -z \"$changed\" ]; then echo @noop; exit 0; fi\n\
         if ! out=$({test} 2>&1); then echo \"the web server rejected the change:\" >&2; printf '%s\\n' \"$out\" | tail -n 8 >&2; exit 5; fi\n\
         systemctl reload {unit}\n",
        unit = quote(unit)
    ));
    s
}

/// Removal: stop and disable the service.
pub fn stop_service(l: &Layout) -> String {
    format!(
        "svc={svc}\n\
         if systemctl is-active --quiet \"$svc\" || systemctl is-enabled --quiet \"$svc\" 2>/dev/null; then\n\
         \x20 undo enable_service \"$svc\"\n\
         \x20 systemctl disable --now \"$svc\"\n\
         else echo @noop; fi\n",
        svc = quote(&l.service)
    )
}

/// Removal: set files and folders aside (permanently only in [`clean_up`]).
pub fn move_aside(paths: &[String]) -> String {
    let mut s = String::from("changed=\n");
    for p in paths {
        s.push_str(&format!(
            "p={p}\n\
             if [ -e \"$p\" ]; then mv \"$p\" \"$p.fsip-removed-$STAMP\"; undo rename \"$p.fsip-removed-$STAMP\" \"$p\"; changed=1; fi\n",
            p = quote(p)
        ));
    }
    s.push_str("systemctl daemon-reload 2>/dev/null || true\n[ -n \"$changed\" ] || echo @noop\n");
    s
}

/// Removal: delete the user.
pub fn remove_user(l: &Layout) -> String {
    format!(
        "if id -u {u} >/dev/null 2>&1; then userdel {u}; note \"removed user {u_plain}\"; else echo @noop; fi\n",
        u = quote(&l.user),
        u_plain = l.user
    )
}

/// Removal: delete copies set aside (last step, irreversible).
pub fn clean_up(paths: &[String]) -> String {
    let mut s = String::new();
    for p in paths {
        s.push_str(&format!(
            "for x in {p}.fsip-removed-*; do [ -e \"$x\" ] && rm -rf -- \"$x\"; done\n",
            p = quote(p)
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh_ok(script: &str) {
        // Check syntax with sh -n (without executing).
        let out = std::process::Command::new("sh")
            .arg("-n")
            .arg("-c")
            .arg(format!("{}{script}", prelude("/tmp/x", "20261213-120000")))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{script}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn all_scripts_are_valid_sh() {
        let l = Layout::standard();
        for s in [
            create_user(&l),
            create_dirs(&l),
            install_program(&l, "ab12"),
            write_config(&l, &["--domain".into(), "a'b.de".into()], true),
            install_key(&l, "entitlements.key"),
            service_unit(&l),
            register_admin(&l, "AAAA", "id1", "FSIP Studio (Anna's laptop)", true),
            start_service(&l, None),
            start_service(&l, Some(443)),
            caddy(
                "/etc/caddy/Caddyfile",
                "/etc/caddy/fsip.caddy",
                "fsip.caddy",
            ),
            nginx(
                "/etc/nginx/sites-available/fsip.conf",
                Some("/etc/nginx/sites-enabled/fsip.conf"),
                "site.conf",
            ),
            apache(
                "/etc/apache2/sites-available/fsip.conf",
                None,
                "apache2",
                "site.conf",
            ),
            install_certbot("apt", "nginx"),
            install_certbot("dnf", "apache"),
            certificate("store.example.de", "nginx", ""),
            open_firewall("ufw", &[80, 443]),
            open_firewall("firewalld", &[443]),
            harden_firewall(2222),
            auto_updates(&l),
            harden_ssh(&l, "anna", true, true),
            remove_web(
                "caddy",
                &["/etc/caddy/fsip.caddy".into()],
                Some("/etc/caddy/Caddyfile"),
            ),
            remove_web("nginx", &["/etc/nginx/sites-enabled/x".into()], None),
            stop_service(&l),
            move_aside(&[l.bin.clone(), l.etc.clone()]),
            remove_user(&l),
            clean_up(std::slice::from_ref(&l.bin)),
            diagnose(&l),
        ] {
            sh_ok(&s);
        }
        let parts = diagnose_sections("@section\tcheck\nok\n@section\tjournal\na\nb\n");
        assert_eq!(parts[0], ("check".into(), "ok\n".into()));
        assert_eq!(parts[1].1, "a\nb\n");
    }

    #[test]
    fn values_are_quoted() {
        let l = Layout::standard();
        let s = register_admin(&l, "AAAA", "id1", "Anna's $(rm -rf /) laptop", false);
        assert!(s.contains("'Anna'\\''s $(rm -rf /) laptop'"));
        assert!(!s.contains("undo admin_remove"));
    }
}
