/* verify_store: verifies a published store directory completely and offline
 * with libfsip, the way a client does.
 *
 * Usage: verify_store <dir> [origin] [expected-server-id]
 *   origin defaults to https://store.example; the server ID should come from an
 *   independent source (policy, link); without it, trust on first use applies.
 *
 * Step by step (FsipVerifier): root chain, server manifest with origin, timestamp,
 * snapshot, entries, persist state; then the full verification of all files down
 * to every chunk (fsip_inspect_run). Exit code 0 = OK. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "fsip.h"

static const char *dir;

static int fail(const char *what) {
  const char *msg = fsip_last_error();
  fprintf(stderr, "ERROR %s: %s (%s)\n", what, msg ? msg : "-", fsip_last_error_code());
  return 1;
}

/* Reads `<dir>/<path>`; NULL if the file does not exist. */
static uint8_t *read_path(const char *path, size_t *len) {
  char full[4096];
  if (strstr(path, "..")) return NULL;
  snprintf(full, sizeof full, "%s/%s", dir, path);
  FILE *f = fopen(full, "rb");
  if (!f) return NULL;
  if (fseek(f, 0, SEEK_END) != 0) { fclose(f); return NULL; }
  long n = ftell(f);
  if (n < 0 || fseek(f, 0, SEEK_SET) != 0) { fclose(f); return NULL; }
  uint8_t *buf = malloc((size_t)n + 1);
  if (!buf || fread(buf, 1, (size_t)n, f) != (size_t)n) { fclose(f); free(buf); return NULL; }
  fclose(f);
  *len = (size_t)n;
  return buf;
}

/* `https://host[:port]/path?query` → `path` (without the query). */
static const char *path_of_url(const char *url, char *out, size_t cap) {
  const char *p = strstr(url, "://");
  p = p ? strchr(p + 3, '/') : NULL;
  if (!p) return NULL;
  size_t n = strcspn(p + 1, "?#");
  if (n >= cap) return NULL;
  memcpy(out, p + 1, n);
  out[n] = 0;
  return out;
}

/* Callback fetcher: address → file in the folder. */
static FsipStatus fetch_file(void *user, const char *url, size_t max_bytes, FsipFetchResult *result) {
  (void)user;
  char path[2048];
  size_t len = 0;
  if (!path_of_url(url, path, sizeof path)) return FSIP_STATUS_ERR_INVALID_ARGUMENT;
  uint8_t *data = read_path(path, &len);
  if (!data) return FSIP_STATUS_ERR_NOT_FOUND;
  FsipStatus st = len > max_bytes ? FSIP_STATUS_ERR_TOO_LARGE : fsip_fetch_result_set(result, data, len);
  free(data);
  return st;
}

static uint8_t *fetch_url(const char *url, size_t *len) {
  char path[2048];
  return path_of_url(url, path, sizeof path) ? read_path(path, len) : NULL;
}

/* Value of a string field `"name":"…"` (a simple search is enough for libfsip's output). */
static int json_string(const char *json, const char *name, char *out, size_t cap) {
  char key[128];
  snprintf(key, sizeof key, "\"%s\":\"", name);
  const char *p = strstr(json, key);
  if (!p) return 0;
  p += strlen(key);
  size_t n = strcspn(p, "\"");
  if (n >= cap) return 0;
  memcpy(out, p, n);
  out[n] = 0;
  return 1;
}

int main(int argc, char **argv) {
  if (argc < 2) { fprintf(stderr, "usage: verify_store <dir> [origin] [server-id]\n"); return 2; }
  dir = argv[1];
  const char *origin = argc > 2 ? argv[2] : "https://store.example";
  const char *expected = argc > 3 ? argv[3] : NULL;
  const char *host = strstr(origin, "://") ? strstr(origin, "://") + 3 : origin;
  int rc = 1;

  FsipFetcher *fetcher = NULL;
  FsipLocations *loc = NULL;
  FsipVerifier *v = NULL;
  char *info = NULL, *url = NULL, *files = NULL, *state = NULL, *report = NULL;
  uint8_t *manifest = NULL, *data = NULL;
  size_t manifest_len = 0, len = 0;
  FsipBuffer payload = {0}, root_payload = {0};
  char server_id[128];

  if (fsip_fetcher_new(fetch_file, NULL, &fetcher) != FSIP_STATUS_OK) { rc = fail("Fetcher"); goto done; }

  /* 1. First contact: read the server manifest (not yet verified), derive the addresses. */
  manifest = read_path(".well-known/fsip.json", &manifest_len);
  if (!manifest) { fprintf(stderr, "ERROR: .well-known/fsip.json is missing\n"); goto done; }
  if (fsip_server_manifest_inspect(manifest, manifest_len, &info) != FSIP_STATUS_OK) { rc = fail("read server manifest"); goto done; }
  if (!json_string(info, "server_id", server_id, sizeof server_id)) { fprintf(stderr, "ERROR: no server_id\n"); goto done; }
  if (expected && strcmp(expected, server_id) != 0) { fprintf(stderr, "ERROR: server ID %s instead of %s\n", server_id, expected); goto done; }
  if (fsip_locations_new(origin, manifest, manifest_len, &loc) != FSIP_STATUS_OK) { rc = fail("locations"); goto done; }

  /* 2. Root chain: root/1.json against the server ID, then every further version until 404. */
  if (fsip_locations_url(loc, FSIP_URL_KIND_ROOT, 1, NULL, NULL, &url) != FSIP_STATUS_OK) { rc = fail("address"); goto done; }
  data = fetch_url(url, &len);
  fsip_string_free(&url);
  if (!data || fsip_verifier_new(data, len, server_id, &v) != FSIP_STATUS_OK) { rc = data ? fail("root/1.json") : 1; goto done; }
  free(data);
  data = NULL;
  for (uint64_t n = 2;; n++) {
    if (fsip_locations_url(loc, FSIP_URL_KIND_ROOT, n, NULL, NULL, &url) != FSIP_STATUS_OK) { rc = fail("address"); goto done; }
    data = fetch_url(url, &len);
    fsip_string_free(&url);
    if (!data) break; /* 404: end of the chain */
    if (fsip_verifier_update_root(v, data, len) != FSIP_STATUS_OK) { rc = fail("root update"); goto done; }
    free(data);
    data = NULL;
  }

  /* 3. Now verify the server manifest (role targets, origin in the root). */
  if (fsip_verifier_verify_server_manifest(v, manifest, manifest_len, host, 0, &payload) != FSIP_STATUS_OK) { rc = fail("server manifest"); goto done; }
  fsip_buffer_free(&payload);

  /* 4. Timestamp → snapshot (hash from the verified timestamp). */
  if (fsip_locations_url(loc, FSIP_URL_KIND_TIMESTAMP, 0, NULL, NULL, &url) != FSIP_STATUS_OK) { rc = fail("address"); goto done; }
  data = fetch_url(url, &len);
  fsip_string_free(&url);
  if (!data || fsip_verifier_verify_timestamp(v, data, len, &payload) != FSIP_STATUS_OK) { rc = data ? fail("Timestamp") : 1; goto done; }
  free(data);
  data = NULL;
  char snap_hash[128];
  const char *snap_obj = strstr((const char *)payload.data, "\"snapshot\":");
  int have_hash = snap_obj && json_string(snap_obj, "hash", snap_hash, sizeof snap_hash);
  fsip_buffer_free(&payload);
  if (!have_hash) { fprintf(stderr, "ERROR: Timestamp without snapshot hash\n"); goto done; }
  if (fsip_locations_url(loc, FSIP_URL_KIND_CONTENT, 0, "snapshot", snap_hash, &url) != FSIP_STATUS_OK) { rc = fail("address"); goto done; }
  data = fetch_url(url, &len);
  fsip_string_free(&url);
  if (!data || fsip_verifier_verify_snapshot(v, data, len, &payload) != FSIP_STATUS_OK) { rc = data ? fail("Snapshot") : 1; goto done; }
  fsip_buffer_free(&payload);
  free(data);
  data = NULL;

  /* 5. All entries of the snapshot (tree nodes are verified against their hash). */
  if (fsip_verifier_collect(v, fetcher, loc, &files) != FSIP_STATUS_OK) { rc = fail("snapshot entries"); goto done; }
  printf("Snapshot: %s\n", files);

  /* 6. Persist the state (rollback protection across restarts). */
  if (fsip_verifier_export(v, &root_payload, &state) != FSIP_STATUS_OK) { rc = fail("state"); goto done; }
  printf("State: %s\n", state);

  /* 7. Full verification of all files down to every chunk. */
  FsipStatus st = fsip_inspect_run(fetcher, origin, server_id, 1, &report);
  printf("Report: %s\n", report ? report : "-");
  if (st != FSIP_STATUS_OK) { rc = fail("verification"); goto done; }
  printf("Result: OK (%s)\n", server_id);
  rc = 0;

done:
  free(manifest);
  free(data);
  fsip_buffer_free(&payload);
  fsip_buffer_free(&root_payload);
  fsip_string_free(&info);
  fsip_string_free(&url);
  fsip_string_free(&files);
  fsip_string_free(&state);
  fsip_string_free(&report);
  fsip_verifier_free(&v);
  fsip_locations_free(&loc);
  fsip_fetcher_free(&fetcher);
  return rc;
}
