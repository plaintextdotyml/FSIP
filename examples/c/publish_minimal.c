/* publish_minimal: generates keys and signs a minimal store with libfsip.
 *
 * Usage: publish_minimal <output-dir> [origin-host]
 *   Passphrase for the sealed key files from FSIP_DEMO_PASSPHRASE
 *   (the default is for demonstrations only).
 *
 * Result (mirrors the URL paths, can be served by any web server):
 *   .well-known/fsip.json, fsip/pub/root/1.json, fsip/pub/timestamp.json,
 *   fsip/pub/{snapshot,snapshot-node,items,releases,manifests,assets}/…,
 *   fsip/chunks/…, keys/<role>.key.json (sealed, do NOT publish).
 * Verify: verify_store <output-dir>. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <direct.h>
#define MKDIR(p) _mkdir(p)
#else
#include <sys/stat.h>
#define MKDIR(p) mkdir(p, 0755)
#endif

#include "fsip.h"

static const char *out_dir;

/* Aborts with the library's message. */
static void check(FsipStatus st, const char *what) {
  if (st != FSIP_STATUS_OK) {
    const char *msg = fsip_last_error();
    fprintf(stderr, "%s: %s (%s)\n", what, msg ? msg : "-", fsip_last_error_code());
    exit(1);
  }
}

static void mkdirs(const char *rel) {
  char path[4096];
  snprintf(path, sizeof path, "%s/%s", out_dir, rel);
  for (char *p = path + 1; *p; p++) {
    if (*p == '/') {
      *p = 0;
      if (MKDIR(path) != 0 && errno != EEXIST) { perror(path); exit(1); }
      *p = '/';
    }
  }
  if (MKDIR(path) != 0 && errno != EEXIST) { perror(path); exit(1); }
}

static void write_file(const char *rel, const uint8_t *data, size_t len) {
  char path[4096];
  snprintf(path, sizeof path, "%s/%s", out_dir, rel);
  FILE *f = fopen(path, "wb");
  if (!f || (len > 0 && fwrite(data, 1, len, f) != len)) { perror(path); exit(1); }
  fclose(f);
}

/* Writes a content-addressed file `<dir>/<hex>.json` and returns its hash. */
static char *write_content(const char *dir, const FsipBuffer *file) {
  char *hash = NULL, rel[512];
  check(fsip_sha256(file->data, file->len, &hash), "sha256");
  snprintf(rel, sizeof rel, "fsip/pub/%s/%s.json", dir, hash + 7);
  write_file(rel, file->data, file->len);
  return hash; /* sha256:<hex>, free with fsip_string_free */
}

static void sign1(const char *kind, const FsipBuffer *payload, const FsipKeyPair *key, FsipBuffer *out) {
  const FsipKeyPair *signers[1] = {key};
  check(fsip_sign(kind, payload->data, payload->len, signers, 1, out), kind);
}

static void sign_str(const char *kind, const char *json, const FsipKeyPair *key, FsipBuffer *out) {
  const FsipKeyPair *signers[1] = {key};
  check(fsip_sign(kind, (const uint8_t *)json, strlen(json), signers, 1, out), kind);
}

enum { R1, R2, R3, TARGETS, SNAPSHOT, TIMESTAMP, ENTITLEMENTS, NKEYS };
static const char *ROLE[NKEYS] = {"root", "root", "root", "targets", "snapshot", "timestamp", "entitlements"};

int main(int argc, char **argv) {
  if (argc < 2) { fprintf(stderr, "usage: publish_minimal <dir> [origin-host]\n"); return 2; }
  out_dir = argv[1];
  const char *origin = argc > 2 ? argv[2] : "store.example";
  const char *pass = getenv("FSIP_DEMO_PASSPHRASE");
  if (!pass) pass = "for-the-demo-only-123";
  if ((fsip_abi_version() / 10000) != FSIP_ABI_VERSION_MAJOR) { fprintf(stderr, "incompatible libfsip\n"); return 1; }

  mkdirs(".well-known"); mkdirs("fsip/pub/root"); mkdirs("fsip/pub/snapshot"); mkdirs("fsip/pub/snapshot-node");
  mkdirs("fsip/pub/items"); mkdirs("fsip/pub/releases"); mkdirs("fsip/pub/manifests"); mkdirs("fsip/pub/assets");
  mkdirs("fsip/chunks"); mkdirs("keys");

  /* 1. Generate keys and store them sealed. */
  FsipKeyPair *k[NKEYS] = {0};
  char *pub[NKEYS] = {0};
  for (int i = 0; i < NKEYS; i++) {
    char *id = NULL, rel[256];
    FsipBuffer sealed = {0};
    check(fsip_keypair_generate(&k[i]), "key");
    check(fsip_keypair_public(k[i], &id, &pub[i]), "public key");
    check(fsip_keypair_seal(k[i], ROLE[i], pass, &sealed), "seal");
    snprintf(rel, sizeof rel, "keys/%s-%d.key.json", ROLE[i], i);
    write_file(rel, sealed.data, sealed.len);
    fsip_buffer_free(&sealed);
    fsip_string_free(&id);
  }

  /* 2. Root 1: three root keys with threshold 2, one key each for the other roles. */
  char spec[4096];
  snprintf(spec, sizeof spec,
           "{\"version\":1,\"expires_in_secs\":31536000,\"origins\":[\"%s\"],\"roles\":{"
           "\"root\":{\"keys\":[\"%s\",\"%s\",\"%s\"],\"threshold\":2},"
           "\"targets\":{\"keys\":[\"%s\"],\"threshold\":1},"
           "\"snapshot\":{\"keys\":[\"%s\"],\"threshold\":1},"
           "\"timestamp\":{\"keys\":[\"%s\"],\"threshold\":1},"
           "\"entitlements\":{\"keys\":[\"%s\"],\"threshold\":1}}}",
           origin, pub[R1], pub[R2], pub[R3], pub[TARGETS], pub[SNAPSHOT], pub[TIMESTAMP], pub[ENTITLEMENTS]);
  FsipBuffer root_payload = {0}, root_file = {0};
  check(fsip_root_build(spec, &root_payload), "build root");
  const FsipKeyPair *root_signers[2] = {k[R1], k[R2]};
  check(fsip_sign("root", root_payload.data, root_payload.len, root_signers, 2, &root_file), "sign root");
  write_file("fsip/pub/root/1.json", root_file.data, root_file.len);
  char *server_id = NULL;
  check(fsip_root_server_id(root_file.data, root_file.len, &server_id), "server ID");

  /* 3. Server manifest (role targets). */
  const char *icon = "PNG? No, just a sample image.";
  char *icon_hash = NULL, rel[512], json[8192];
  check(fsip_sha256((const uint8_t *)icon, strlen(icon), &icon_hash), "sha256");
  snprintf(rel, sizeof rel, "fsip/pub/assets/%s", icon_hash + 7);
  write_file(rel, (const uint8_t *)icon, strlen(icon));
  snprintf(json, sizeof json,
           "{\"fsip\":[\"2027-01\"],\"version\":1,\"server\":{\"name\":{\"en\":\"Mini Store\"}},"
           "\"id\":\"%s\",\"profiles\":{\"core\":1},\"requires\":[\"core@1\"]}", server_id);
  FsipBuffer manifest = {0};
  sign_str("server", json, k[TARGETS], &manifest);
  write_file(".well-known/fsip.json", manifest.data, manifest.len);

  /* 4. One chunk (zstd) and the release manifest with parts. */
  const char *text = "Hello FSIP!\n";
  char *chunk_json = NULL;
  FsipBuffer stored = {0};
  check(fsip_chunk_encode((const uint8_t *)text, strlen(text), "zstd", NULL, NULL, NULL, 0, &chunk_json, &stored), "chunk");
  char *chunk_hash = NULL;
  check(fsip_sha256(stored.data, stored.len, &chunk_hash), "sha256");
  snprintf(rel, sizeof rel, "fsip/chunks/%s", chunk_hash + 7);
  write_file(rel, stored.data, stored.len);
  char entries[4096];
  snprintf(entries, sizeof entries, "[{\"type\":\"file\",\"path\":\"hello.txt\",\"size\":%zu,\"chunks\":[%s]}]",
           strlen(text), chunk_json);
  FsipReleaseBuild *rb = NULL;
  check(fsip_release_build("{\"item\":\"de.example.hello\",\"seq\":1,\"target\":{\"os\":\"linux\",\"arch\":\"x64\"}}",
                           entries, &rb), "build release");
  FsipBuffer head = {0}, head_file = {0};
  size_t nparts = 0;
  check(fsip_release_build_head(rb, &head, &nparts), "Kopf");
  sign1("manifest", &head, k[TARGETS], &head_file);
  char *head_hash = write_content("manifests", &head_file);
  for (size_t i = 0; i < nparts; i++) {
    char *ph = NULL;
    FsipBuffer pb = {0};
    check(fsip_release_build_part(rb, i, &ph, &pb), "Teil");
    snprintf(rel, sizeof rel, "fsip/pub/manifests/%s.json", ph + 7);
    write_file(rel, pb.data, pb.len);
    fsip_buffer_free(&pb);
    fsip_string_free(&ph);
  }

  /* 5. Release list and product page (role targets). */
  snprintf(json, sizeof json,
           "{\"item\":\"de.example.hello\",\"version\":1,\"default_channel\":\"stable\",\"releases\":[{\"seq\":1,\"version\":\"1.0.0\","
           "\"targets\":[{\"os\":\"linux\",\"arch\":\"x64\",\"manifest\":\"%s\"}]}]}", head_hash);
  FsipBuffer releases = {0};
  sign_str("releases", json, k[TARGETS], &releases);
  char *releases_hash = write_content("releases", &releases);
  snprintf(json, sizeof json,
           "{\"id\":\"de.example.hello\",\"kind\":\"app\",\"name\":{\"en\":\"Hello\"},\"summary\":{\"en\":\"Says hello\"},"
           "\"icon\":\"%s\",\"access\":\"free\",\"publisher\":\"Example\",\"developer\":\"Example\",\"description\":[]}",
           icon_hash);
  FsipBuffer item = {0};
  sign_str("item", json, k[TARGETS], &item);
  char *item_hash = write_content("items", &item);

  /* 6. Snapshot as a tree (4 buckets) and timestamp. */
  snprintf(json, sizeof json,
           "{\"items/de.example.hello\":{\"hash\":\"%s\",\"version\":1},"
           "\"releases/de.example.hello\":{\"hash\":\"%s\",\"version\":1}}", item_hash, releases_hash);
  const uint32_t fanout[1] = {4};
  FsipSnapshotBuild *sb = NULL;
  check(fsip_snapshot_build(1, 7 * 86400, json, fanout, 1, NULL, &sb), "build snapshot");
  FsipBuffer snap_payload = {0}, snap_file = {0};
  size_t nnodes = 0;
  check(fsip_snapshot_build_payload(sb, &snap_payload, &nnodes), "Snapshot");
  for (size_t i = 0; i < nnodes; i++) {
    char *nh = NULL;
    FsipBuffer nb = {0};
    check(fsip_snapshot_build_node(sb, i, &nh, &nb), "node");
    snprintf(rel, sizeof rel, "fsip/pub/snapshot-node/%s.json", nh + 7);
    write_file(rel, nb.data, nb.len);
    fsip_buffer_free(&nb);
    fsip_string_free(&nh);
  }
  sign1("snapshot", &snap_payload, k[SNAPSHOT], &snap_file);
  char *snap_hash = write_content("snapshot", &snap_file);
  FsipBuffer ts_payload = {0}, ts_file = {0};
  check(fsip_timestamp_build(1, 86400, snap_file.data, snap_file.len, &ts_payload), "build timestamp");
  sign1("timestamp", &ts_payload, k[TIMESTAMP], &ts_file);
  write_file("fsip/pub/timestamp.json", ts_file.data, ts_file.len);

  printf("server_id=%s\n", server_id);

  /* Clean up: every output is freed exactly once (freeing sets it to NULL). */
  FsipBuffer *bufs[] = {&root_payload, &root_file, &manifest, &stored, &head, &head_file, &releases,
                        &item, &snap_payload, &snap_file, &ts_payload, &ts_file};
  for (size_t i = 0; i < sizeof bufs / sizeof bufs[0]; i++) fsip_buffer_free(bufs[i]);
  char **strs[] = {&server_id, &icon_hash, &chunk_json, &chunk_hash, &head_hash, &releases_hash, &item_hash, &snap_hash};
  for (size_t i = 0; i < sizeof strs / sizeof strs[0]; i++) fsip_string_free(strs[i]);
  fsip_snapshot_build_free(&sb);
  fsip_release_build_free(&rb);
  for (int i = 0; i < NKEYS; i++) { fsip_keypair_free(&k[i]); fsip_string_free(&pub[i]); }
  return 0;
}
