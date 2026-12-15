/* dpop_roundtrip: a client creates DPoP proofs, a server verifies them with libfsip.
 *
 * Shows: PKCE, DPoP keys (generate, export, import), creating a proof, verification
 * with the built-in replay store and with a custom one (callback), rejection of
 * replays, a wrong method, a wrong token and a foreign key, the token endpoint
 * response, Problem Details. Exit code 0 = everything as expected. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "fsip.h"

static int failures = 0;

#define EXPECT(call, want)                                                                   \
  do {                                                                                       \
    FsipStatus st_ = (call);                                                                 \
    if (st_ != (want)) {                                                                     \
      fprintf(stderr, "ERROR %s:%d: %s -> %s, expected %s (%s)\n", __FILE__, __LINE__, #call, \
              fsip_status_name(st_), fsip_status_name(want),                                 \
              fsip_last_error() ? fsip_last_error() : "-");                                  \
      failures++;                                                                            \
    }                                                                                        \
  } while (0)

/* Custom replay store: a small table (a real server would use e.g. Redis). */
struct seen { char keys[16][200]; int n; };

static int32_t remember(void *user, const char *key, int64_t expires_unix, int64_t now_unix) {
  struct seen *s = user;
  (void)expires_unix;
  (void)now_unix;
  for (int i = 0; i < s->n; i++)
    if (strcmp(s->keys[i], key) == 0) return 0;
  if (s->n == 16 || strlen(key) >= sizeof s->keys[0]) return 0; /* full: reject */
  strcpy(s->keys[s->n++], key);
  return 1;
}

static char *proof(const FsipDpopKey *k, const char *method, const char *url, const char *token) {
  char *p = NULL;
  EXPECT(fsip_dpop_proof(k, method, url, token, NULL, &p), FSIP_STATUS_OK);
  return p;
}

int main(void) {
  const char *url = "https://store.example/fsip/me/session";
  const char *token = "access-token-from-the-token-endpoint";

  /* PKCE for the sign-in. */
  char *verifier = NULL, *challenge = NULL, *again = NULL;
  EXPECT(fsip_pkce_generate(&verifier, &challenge), FSIP_STATUS_OK);
  EXPECT(fsip_pkce_challenge(verifier, &again), FSIP_STATUS_OK);
  if (!challenge || !again || strcmp(challenge, again) != 0) { fprintf(stderr, "PKCE does not match\n"); failures++; }
  fsip_string_free(&again); /* outputs are overwritten by the next call, not freed */
  EXPECT(fsip_pkce_challenge("too-short", &again), FSIP_STATUS_ERR_INVALID_ARGUMENT);

  /* The device's DPoP key; its thumbprint = cnf.jkt in the token. */
  FsipDpopKey *key = NULL, *loaded = NULL, *other = NULL;
  char *jkt = NULL, *jkt2 = NULL, *secret = NULL, *other_jkt = NULL;
  EXPECT(fsip_dpop_key_generate(&key), FSIP_STATUS_OK);
  EXPECT(fsip_dpop_key_public(key, &jkt, NULL), FSIP_STATUS_OK);
  EXPECT(fsip_dpop_key_export(key, &secret), FSIP_STATUS_OK);
  EXPECT(fsip_dpop_key_import(secret, &loaded), FSIP_STATUS_OK);
  EXPECT(fsip_dpop_key_public(loaded, &jkt2, NULL), FSIP_STATUS_OK);
  if (!jkt || !jkt2 || strcmp(jkt, jkt2) != 0) { fprintf(stderr, "key differs after import\n"); failures++; }
  EXPECT(fsip_dpop_key_generate(&other), FSIP_STATUS_OK);
  EXPECT(fsip_dpop_key_public(other, &other_jkt, NULL), FSIP_STATUS_OK);

  /* Server: verifier with the built-in replay store. */
  FsipDpopVerifier *dv = NULL;
  EXPECT(fsip_dpop_verifier_new(NULL, NULL, 0, 0, &dv), FSIP_STATUS_OK);
  char *p = proof(loaded, "GET", "https://store.example/fsip/me/session?x=1", token);
  EXPECT(fsip_dpop_verify(dv, p, "GET", url, token, jkt), FSIP_STATUS_OK);
  EXPECT(fsip_dpop_verify(dv, p, "GET", url, token, jkt), FSIP_STATUS_ERR_REPLAY);
  fsip_string_free(&p);
  p = proof(key, "GET", url, token);
  EXPECT(fsip_dpop_verify(dv, p, "POST", url, token, jkt), FSIP_STATUS_ERR_AUTH);           /* htm */
  EXPECT(fsip_dpop_verify(dv, p, "GET", "https://evil.example/fsip/me/session", token, jkt), FSIP_STATUS_ERR_AUTH); /* htu */
  EXPECT(fsip_dpop_verify(dv, p, "GET", url, "other-token", jkt), FSIP_STATUS_ERR_AUTH);  /* ath */
  EXPECT(fsip_dpop_verify(dv, p, "GET", url, token, other_jkt), FSIP_STATUS_ERR_AUTH);      /* cnf.jkt */
  EXPECT(fsip_dpop_verify(dv, "not.a.jwt", "GET", url, token, jkt), FSIP_STATUS_ERR_AUTH);
  fsip_string_free(&p);

  /* Custom replay store via callback. */
  struct seen seen = {.n = 0};
  FsipDpopVerifier *dv2 = NULL;
  EXPECT(fsip_dpop_verifier_new(remember, &seen, 60, 5, &dv2), FSIP_STATUS_OK);
  p = proof(key, "POST", "https://store.example/fsip/me/orders", token);
  EXPECT(fsip_dpop_verify(dv2, p, "POST", "https://store.example/fsip/me/orders", token, jkt), FSIP_STATUS_OK);
  EXPECT(fsip_dpop_verify(dv2, p, "POST", "https://store.example/fsip/me/orders", token, jkt), FSIP_STATUS_ERR_REPLAY);
  if (seen.n != 1) { fprintf(stderr, "callback stored %d times\n", seen.n); failures++; }
  fsip_string_free(&p);

  /* Token endpoint response: only DPoP-bound tokens. */
  const char *ok_body = "{\"access_token\":\"t\",\"token_type\":\"DPoP\",\"expires_in\":300,\"refresh_token\":\"r\"}";
  const char *bearer = "{\"access_token\":\"t\",\"token_type\":\"Bearer\",\"expires_in\":300}";
  char *tokens = NULL;
  EXPECT(fsip_token_response_parse((const uint8_t *)ok_body, strlen(ok_body), &tokens), FSIP_STATUS_OK);
  fsip_string_free(&tokens);
  EXPECT(fsip_token_response_parse((const uint8_t *)bearer, strlen(bearer), &tokens), FSIP_STATUS_ERR_AUTH);

  /* Problem Details for a rejection. */
  char *problem = NULL;
  uint16_t status = 0;
  EXPECT(fsip_problem_new("auth_required", "Sign-in required", NULL, &problem, &status), FSIP_STATUS_OK);
  if (status != 401 || !problem || !strstr(problem, "\"fsip_code\":\"auth_required\"")) { fprintf(stderr, "wrong problem document\n"); failures++; }
  fsip_string_free(&problem);
  EXPECT(fsip_problem_new("does_not_exist", "x", NULL, &problem, &status), FSIP_STATUS_ERR_INVALID_ARGUMENT);

  char **strs[] = {&verifier, &challenge, &again, &jkt, &jkt2, &secret, &other_jkt, &tokens, &problem};
  for (size_t i = 0; i < sizeof strs / sizeof strs[0]; i++) fsip_string_free(strs[i]);
  fsip_dpop_verifier_free(&dv);
  fsip_dpop_verifier_free(&dv2);
  fsip_dpop_key_free(&key);
  fsip_dpop_key_free(&loaded);
  fsip_dpop_key_free(&other);
  fsip_dpop_key_free(&other); /* twice: harmless, the pointer is already NULL */

  if (failures) { fprintf(stderr, "%d errors\n", failures); return 1; }
  printf("dpop_roundtrip: all checks passed\n");
  return 0;
}
