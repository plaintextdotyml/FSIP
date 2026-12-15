//! Entries for existing web servers: an own block for the FSIP domain that
//! forwards everything to `fsip-serverd` on this machine. Existing sites stay
//! untouched.

/// Header line in every generated file.
pub const MARK: &str = "Managed by FSIP Studio";

/// Caddy: own site block (included via `import`). Caddy obtains the certificate
/// itself, sets `X-Forwarded-For` and discards the client's value.
pub fn caddy(domain: &str, backend: &str) -> String {
    format!(
        "# FSIP store {domain} – {MARK}.\n\
         # Remove it with “Remove FSIP from server” in FSIP Studio.\n\
         {domain} {{\n\
         \t# Probes and metrics stay internal.\n\
         \t@fsip_internal path /livez /readyz /metrics\n\
         \trespond @fsip_internal 404\n\
         \treverse_proxy {backend} {{\n\
         \t\t# Live notices (SSE) without buffering.\n\
         \t\tflush_interval -1\n\
         \t}}\n\
         }}\n"
    )
}

/// nginx: own `server` block on port 80; certbot adds HTTPS.
pub fn nginx(domain: &str, backend: &str) -> String {
    format!(
        "# FSIP store {domain} – {MARK}.\n\
         # Remove it with “Remove FSIP from server” in FSIP Studio.\n\
         server {{\n\
         \x20   listen 80;\n\
         \x20   listen [::]:80;\n\
         \x20   server_name {domain};\n\
         \n\
         \x20   location = /livez   {{ return 404; }}\n\
         \x20   location = /readyz  {{ return 404; }}\n\
         \x20   location = /metrics {{ return 404; }}\n\
         \n\
         \x20   # Uploads from FSIP Studio (chunks up to 64 MiB).\n\
         \x20   client_max_body_size 80m;\n\
         \n\
         \x20   location / {{\n\
         \x20       proxy_pass http://{backend};\n\
         \x20       proxy_http_version 1.1;\n\
         \x20       proxy_set_header Connection \"\";\n\
         \x20       proxy_set_header Host $host;\n\
         \x20       proxy_set_header X-Forwarded-For $remote_addr;\n\
         \x20       proxy_set_header X-Forwarded-Proto $scheme;\n\
         \x20       proxy_buffering off;\n\
         \x20       proxy_request_buffering off;\n\
         \x20       proxy_read_timeout 1h;\n\
         \x20       proxy_max_temp_file_size 0;\n\
         \x20   }}\n\
         }}\n"
    )
}

/// Apache: own `VirtualHost` on port 80; certbot adds HTTPS.
pub fn apache(domain: &str, backend: &str) -> String {
    format!(
        "# FSIP store {domain} – {MARK}.\n\
         # Remove it with “Remove FSIP from server” in FSIP Studio.\n\
         <VirtualHost *:80>\n\
         \x20   ServerName {domain}\n\
         \x20   ProxyPreserveHost On\n\
         \x20   ProxyRequests Off\n\
         \x20   RequestHeader unset X-Forwarded-For early\n\
         \x20   LimitRequestBody 83886080\n\
         \x20   <LocationMatch \"^/(livez|readyz|metrics)$\">\n\
         \x20       Require all denied\n\
         \x20   </LocationMatch>\n\
         \x20   ProxyPass / http://{backend}/ flushpackets=on timeout=3600\n\
         \x20   ProxyPassReverse / http://{backend}/\n\
         </VirtualHost>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caddy_block() {
        let c = caddy("store.example.de", "127.0.0.1:8480");
        assert!(c.contains("store.example.de {\n"));
        assert!(c.contains("reverse_proxy 127.0.0.1:8480 {"));
        assert!(c.contains("flush_interval -1"));
        // The block is a valid Caddyfile section on its own.
        let mut f = crate::survey::caddy::Caddyfile::default();
        crate::survey::caddy::parse(&c, "fsip.caddy", &mut f);
        assert_eq!(crate::survey::caddy::hosts(&f), vec!["store.example.de"]);
    }

    #[test]
    fn nginx_block() {
        let n = nginx("store.example.de", "127.0.0.1:8480");
        let p = crate::survey::nginx::parse(&format!("# configuration file /x:\n{n}"));
        assert_eq!(p.servers.len(), 1);
        assert_eq!(p.servers[0].names, vec!["store.example.de"]);
        assert!(n.contains("proxy_pass http://127.0.0.1:8480;"));
        assert!(n.contains("client_max_body_size 80m;"));
    }

    #[test]
    fn apache_block() {
        let a = apache("store.example.de", "127.0.0.1:8480");
        assert!(a.contains("ServerName store.example.de"));
        assert!(a.contains("ProxyPass / http://127.0.0.1:8480/"));
    }
}
