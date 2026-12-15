/* C ABI error paths from C: NULL pointers, wrong lengths, invalid UTF-8,
 * double free, wrong handles, empty outputs on errors, stable codes.
 * Usage: fsip_test [FIXTURE-DIR] (files from tests/c_examples.rs). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "fsip.h"

static int failures = 0;

#define CHECK(cond, msg)                                                                    \
  do {                                                                                      \
    if (!(cond)) {                                                                          \
      const char *e_ = fsip_last_error();                                                   \
      fprintf(stderr, "FAIL: %s (%s:%d) last message: %s\n", msg, __FILE__, __LINE__, \
              e_ ? e_ : "-");                                                               \
      failures++;                                                                           \
    }                                                                                       \
  } while (0)

static unsigned char *read_file(const char *dir, const char *name, size_t *len) {
  char path[4096];
  snprintf(path, sizeof path, "%s/%s", dir, name);
  FILE *f = fopen(path, "rb");
  if (!f) return NULL;
  fseek(f, 0, SEEK_END);
  long n = ftell(f);
  fseek(f, 0, SEEK_SET);
  unsigned char *buf = malloc((size_t)n + 1);
  if (!buf || fread(buf, 1, (size_t)n, f) != (size_t)n) { fclose(f); free(buf); return NULL; }
  fclose(f);
  buf[n] = 0;
  *len = (size_t)n;
  return buf;
}

static void test_info(void) {
  CHECK(strcmp(fsip_spec_version(), "2027-01") == 0, "spec version");
  CHECK(strlen(fsip_version()) > 0, "Version");
  CHECK(fsip_abi_version() == FSIP_ABI_VERSION, "ABI version");
  CHECK(strcmp(fsip_status_name(FSIP_STATUS_ERR_ROLLBACK), "rollback") == 0, "status name");
  char *h = NULL;
  CHECK(fsip_sha256((const uint8_t *)"abc", 3, &h) == FSIP_STATUS_OK, "sha256");
  CHECK(h && strcmp(h, "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") == 0, "sha256 value");
  CHECK(strcmp(fsip_last_error_code(), "ok") == 0, "no error after success");
  fsip_string_free(&h);
  CHECK(h == NULL, "free sets NULL");
  fsip_string_free(&h); /* twice: harmless */
  fsip_string_free(NULL);
}

static void test_null_and_lengths(void) {
  char *s = NULL;
  CHECK(fsip_sha256((const uint8_t *)"abc", 3, NULL) == FSIP_STATUS_ERR_NULL, "NULL output");
  CHECK(strcmp(fsip_last_error_code(), "invalid_argument") == 0, "Code invalid_argument");
  CHECK(fsip_last_error_status() == FSIP_STATUS_ERR_NULL, "last status");
  CHECK(fsip_sha256(NULL, 5, &s) == FSIP_STATUS_ERR_NULL && s == NULL, "NULL data with length");
  CHECK(fsip_sha256(NULL, 0, &s) == FSIP_STATUS_OK, "NULL allowed with length 0");
  fsip_string_free(&s);

  FsipKeyPair *kp = NULL;
  const uint8_t seed[33] = {1};
  CHECK(fsip_keypair_from_seed(seed, 31, &kp) == FSIP_STATUS_ERR_INVALID_ARGUMENT && kp == NULL, "seed too short");
  CHECK(fsip_keypair_from_seed(seed, 33, &kp) == FSIP_STATUS_ERR_INVALID_ARGUMENT, "seed too long");
  CHECK(fsip_keypair_from_seed(seed, 32, &kp) == FSIP_STATUS_OK && kp != NULL, "Seed 32");
  FsipKeyring *ring = NULL;
  CHECK(fsip_keyring_new(&ring) == FSIP_STATUS_OK, "keyring");
  CHECK(fsip_keyring_add(ring, "k1", seed, 16) == FSIP_STATUS_ERR_INVALID_ARGUMENT, "key 16 bytes");
  CHECK(fsip_keyring_add(ring, "", seed, 32) == FSIP_STATUS_ERR_INVALID_ARGUMENT, "empty key_id");
  CHECK(fsip_keyring_add(ring, "k1", seed, 32) == FSIP_STATUS_OK, "key 32 bytes");

  /* Wrong handle type: detected, not used. */
  CHECK(fsip_keyring_add((const FsipKeyring *)(const void *)kp, "k2", seed, 32) == FSIP_STATUS_ERR_HANDLE, "wrong handle type");
  CHECK(fsip_keyring_add(NULL, "k2", seed, 32) == FSIP_STATUS_ERR_HANDLE, "NULL handle");
  size_t n = 0;
  CHECK(fsip_keyring_len(ring, &n) == FSIP_STATUS_OK && n == 1, "one key");

  fsip_keyring_free(&ring);
  CHECK(ring == NULL, "handle NULL after free");
  fsip_keyring_free(&ring);
  fsip_keyring_free(NULL);
  fsip_keypair_free(&kp);

  /* Invalid UTF-8. */
  const char bad[] = {'s', 'h', (char)0xff, (char)0xfe, 0};
  FsipBuffer out = {0};
  CHECK(fsip_root_bootstrap((const uint8_t *)"{}", 2, bad, &out) == FSIP_STATUS_ERR_UTF8, "UTF-8");
  CHECK(strcmp(fsip_last_error_code(), "invalid_utf8") == 0, "Code invalid_utf8");
  CHECK(out.data == NULL && out.len == 0, "empty output on error");
  fsip_buffer_free(&out);
  fsip_buffer_free(NULL);
}

static void test_publish_refuses_invalid(void) {
  FsipKeyPair *kp = NULL;
  FsipBuffer f = {0};
  CHECK(fsip_keypair_generate(&kp) == FSIP_STATUS_OK, "key");
  const FsipKeyPair *signers[1] = {kp};
  /* A release manifest with a duplicate bucket is not signed. */
  const char *bad_manifest =
      "{\"item\":\"de.x\",\"seq\":1,\"target\":{\"os\":\"linux\",\"arch\":\"x64\"},\"size\":0,\"parts\":["
      "{\"hash\":\"sha256:0000000000000000000000000000000000000000000000000000000000000001\",\"bucket\":1},"
      "{\"hash\":\"sha256:0000000000000000000000000000000000000000000000000000000000000002\",\"bucket\":1}]}";
  CHECK(fsip_sign("manifest", (const uint8_t *)bad_manifest, strlen(bad_manifest), signers, 1, &f) == FSIP_STATUS_ERR_PARSE, "duplicate bucket");
  CHECK(fsip_sign("does-not-exist", (const uint8_t *)"{}", 2, signers, 1, &f) == FSIP_STATUS_ERR_UNSUPPORTED, "unknown kind");
  CHECK(fsip_sign("item", (const uint8_t *)"{}", 2, signers, 0, &f) == FSIP_STATUS_ERR_INVALID_ARGUMENT, "without keys");
  CHECK(fsip_sign("item", (const uint8_t *)"{}", 2, NULL, 1, &f) == FSIP_STATUS_ERR_NULL, "key list NULL");
  CHECK(fsip_keypair_seal(kp, "targets", "short", &f) == FSIP_STATUS_ERR_KEY, "short passphrase");
  FsipReleaseBuild *rb = NULL;
  CHECK(fsip_release_build("{\"item\":\"de.x\",\"seq\":1,\"target\":{\"os\":\"linux\",\"arch\":\"x64\"}}",
                           "[{\"type\":\"file\",\"path\":\"../escape\",\"size\":0,\"chunks\":[]}]", &rb) == FSIP_STATUS_ERR_PATH,
        "path with ..");
  CHECK(rb == NULL, "no handle on error");
  fsip_keypair_free(&kp);
}

static void test_fixtures(const char *dir) {
  size_t root_len = 0, sid_len = 0, mf_len = 0;
  unsigned char *root1 = read_file(dir, "root1.json", &root_len);
  unsigned char *sid = read_file(dir, "server_id.txt", &sid_len);
  unsigned char *mf = read_file(dir, "fsip.json", &mf_len);
  CHECK(root1 && sid && mf, "fixture files readable");
  if (!root1 || !sid || !mf) { free(root1); free(sid); free(mf); return; }

  FsipVerifier *v = NULL;
  CHECK(fsip_verifier_new(root1, root_len, (const char *)sid, &v) == FSIP_STATUS_OK, "Verifier");
  FsipVerifier *v2 = NULL;
  CHECK(fsip_verifier_new(root1, root_len,
                          "sha256:0000000000000000000000000000000000000000000000000000000000000000", &v2) == FSIP_STATUS_ERR_SERVER_ID,
        "wrong server ID");
  CHECK(v2 == NULL, "no handle on error");
  FsipBuffer p = {0};
  CHECK(fsip_verifier_verify_server_manifest(v, mf, mf_len, "store.example", 0, &p) == FSIP_STATUS_OK, "server manifest");
  fsip_buffer_free(&p);
  CHECK(fsip_verifier_verify_server_manifest(v, mf, mf_len, "evil.example", 0, &p) == FSIP_STATUS_ERR_ORIGIN, "foreign origin");
  /* Snapshot before timestamp: state error, no output. */
  CHECK(fsip_verifier_verify_snapshot(v, mf, mf_len, &p) == FSIP_STATUS_ERR_STATE, "order");
  CHECK(strcmp(fsip_last_error_code(), "invalid_state") == 0, "Code invalid_state");
  /* targets file without a verified reference. */
  CHECK(fsip_verifier_verify_target(v, "items/de.x", mf, mf_len, &p) == FSIP_STATUS_ERR_STATE, "without reference");
  /* Tampered signature. */
  unsigned char *copy = malloc(mf_len);
  memcpy(copy, mf, mf_len);
  char *sig = strstr((char *)copy, "\"sig\":\"");
  if (sig) sig[7] = sig[7] == 'A' ? 'B' : 'A';
  CHECK(fsip_verifier_verify_server_manifest(v, copy, mf_len, "store.example", 0, &p) == FSIP_STATUS_ERR_SIGNATURE, "signature");
  free(copy);
  fsip_verifier_free(&v);
  free(root1);
  free(sid);
  free(mf);
}

int main(int argc, char **argv) {
  test_info();
  test_null_and_lengths();
  test_publish_refuses_invalid();
  if (argc > 1) test_fixtures(argv[1]);
  if (failures) {
    fprintf(stderr, "%d failures\n", failures);
    return 1;
  }
  printf("all good\n");
  return 0;
}
