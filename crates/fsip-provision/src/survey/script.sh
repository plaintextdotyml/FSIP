# shellcheck shell=sh
# FSIP Studio: read-only survey of this server. Changes nothing.
# Prints sections "@@name" followed by the raw output of read-only commands.
# Set before this script: FSIP_BIN, FSIP_CONFIG, FSIP_SERVICE, LOGIN_USER.
export LC_ALL=C
s() { printf '\n@@%s\n' "$1"; }
have() { command -v "$1" >/dev/null 2>&1; }

s os; cat /etc/os-release 2>/dev/null
s uname; uname -s 2>/dev/null; uname -r 2>/dev/null; uname -m 2>/dev/null
s hostname; hostname -f 2>/dev/null || hostname 2>/dev/null
s glibc; getconf GNU_LIBC_VERSION 2>/dev/null
s init; cat /proc/1/comm 2>/dev/null
if [ -d /run/systemd/system ]; then echo systemd-running; else
  case "$(systemctl is-system-running 2>/dev/null)" in running|degraded|starting|maintenance) echo systemd-running ;; esac
fi
s mem; grep -E '^(MemTotal|MemAvailable):' /proc/meminfo 2>/dev/null
s disk; df -Pk / /usr/local /var/lib /etc 2>/dev/null
s ip; ip -o addr show scope global 2>/dev/null
s listen; if have ss; then ss -H -ltnp 2>/dev/null; elif have netstat; then netstat -ltnp 2>/dev/null; fi
s services
for u in caddy nginx apache2 httpd traefik docker "$FSIP_SERVICE"; do
  printf '%s %s\n' "$u" "$(systemctl is-active "$u" 2>/dev/null || true)"
done
s commands
for c in caddy nginx apachectl apache2ctl httpd a2enmod a2ensite certbot ufw firewall-cmd nft docker \
  getenforce setsebool restorecon sshd apt-get dnf yum runuser useradd userdel systemctl sha256sum install; do
  p=$(command -v "$c" 2>/dev/null) && printf '%s %s\n' "$c" "$p"
done
s caddyfile
cf=$(systemctl show -p ExecStart caddy 2>/dev/null | sed -n 's/.*--config[ =]\([^ ;]*\).*/\1/p' | head -n1)
[ -n "$cf" ] || cf=/etc/caddy/Caddyfile
printf '#path %s\n' "$cf"
[ -r "$cf" ] && cat "$cf"
s caddy_imports
if [ -r "$cf" ]; then
  d=$(dirname "$cf")
  grep -E '^[[:space:]]*import[[:space:]]' "$cf" | awk '{print $2}' | while read -r pat; do
    case "$pat" in /*) g=$pat ;; *) g="$d/$pat" ;; esac
    for f in $g; do [ -f "$f" ] && { printf '#file %s\n' "$f"; cat "$f"; }; done
  done
fi
s caddy_version; have caddy && caddy version 2>/dev/null | head -n1
s nginx; have nginx && nginx -T 2>/dev/null
s apache; for a in apachectl apache2ctl httpd; do have "$a" && { "$a" -S 2>&1; break; }; done
s docker; have docker && docker ps --format '{{.Names}}	{{.Image}}	{{.Ports}}' 2>/dev/null
s ufw; have ufw && ufw status 2>/dev/null
s firewalld; have firewall-cmd && { firewall-cmd --state 2>/dev/null; firewall-cmd --list-services 2>/dev/null; firewall-cmd --list-ports 2>/dev/null; }
s nft; have nft && nft list ruleset 2>/dev/null | grep -E 'hook input|policy drop|dport' | head -n 40
s selinux; have getenforce && getenforce 2>/dev/null
s fsip
if [ -x "$FSIP_BIN" ]; then printf 'bin %s\n' "$FSIP_BIN"; "$FSIP_BIN" --version 2>/dev/null | sed 's/^/version /'; fi
[ -f "$FSIP_CONFIG" ] && { printf 'config %s\n' "$FSIP_CONFIG"; grep -E '^(public_url|listen|static_dir) *=' "$FSIP_CONFIG" 2>/dev/null; }
printf 'active %s\n' "$(systemctl is-active "$FSIP_SERVICE" 2>/dev/null || true)"
s sudoers; getent group sudo wheel admin 2>/dev/null
s sshd; have sshd && sshd -T 2>/dev/null | grep -E '^(port|passwordauthentication|permitrootlogin|pubkeyauthentication|kbdinteractiveauthentication) '
s sshd_include; grep -iE '^[[:space:]]*include[[:space:]]' /etc/ssh/sshd_config 2>/dev/null
s authkeys
h=$(getent passwd "$LOGIN_USER" 2>/dev/null | cut -d: -f6)
[ -n "$h" ] && [ -r "$h/.ssh/authorized_keys" ] && grep -cE '^(ssh-|ecdsa-|sk-)' "$h/.ssh/authorized_keys"
s auto_updates
dpkg-query -W -f='${Status}\n' unattended-upgrades 2>/dev/null
cat /etc/apt/apt.conf.d/20auto-upgrades 2>/dev/null
s end
