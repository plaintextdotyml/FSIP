# 12. Mutual Verification of Client and Server

**Status:** Normative.

The two directions cannot be verified equally well. The protocol is designed so that security never depends on the other side being honest.

## 12.1 Client Verifies Server: Completely

The client verifies TLS, the server ID, the root chain, `origins`, the signature of every file, the hash of every chunk, and optionally the publisher signature. This secures the chain from the publisher to the installed file end to end, regardless of which CDN or mirror the data passes through.

## 12.2 Server Verifies Client: Only to a Limited Extent

Over an open network, a server cannot prove that a genuine, unmodified client is running at the other end. Every statement a client makes about itself can be forged. Therefore:

1. The server MUST treat every client as untrusted and MUST check all rights itself ([Guide: Server, D2](guide-server.md#d2-security-obligations-of-every-server)). Whatever the client displays or checks is never proof for the server.
2. The server can reliably verify that requests come from the same client installation as at sign-in (DPoP binding) and, for managed devices, that the device belongs to the organization (device certificate via mTLS).
3. The client SHOULD identify itself with the `FSIP-Client` header (name and version). This serves statistics and troubleshooting only, never a security decision.

## 12.3 Optional for Organizations: Device Attestation (Module `attestation@1`)

A company MAY require that the device confirm its state through hardware (TPM on Windows, Secure Enclave on macOS), for example "managed, encrypted, up to date". This runs through the company's identity provider (for example "compliant devices" in Entra ID) and ends up as a claim in the token.

This is deliberately not intended for open public servers: it would lock out every self-built or open-source client, which is exactly what the protocol is meant to enable.

## 12.4 Making Conformance Visible

The conformance tests ([Guide: Client, C4](guide-client.md#c4-libraries-for-custom-clients) and [Guide: Server, D3](guide-server.md#d3-testing-and-operation)) show whether a client or server is implemented correctly. A passed test MAY be published as an attestation of type `x-conformance`. It helps users choose, but never replaces the checks performed during operation.
