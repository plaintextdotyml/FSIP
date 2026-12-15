# Appendix B1. Conformance Seals and Badges

**Status:** Part B (client and ecosystem). Part B is not part of the protocol. It describes how the reference client and its ecosystem are intended to handle the data from Part A. Other clients may solve this differently.

## B1.1 Who May Certify

- The client has a **list of recognized certification bodies** with their keys. The list is distributed like a release over FSIP and is signed.
- Admission to the list is possible only through a public procedure with published criteria, similar to certificate authorities on the web.
- A company policy can add its own certification bodies or remove all others.
- The first certification body should be a separate legal entity, independent of the client publisher. Otherwise a paid seal could bring the free client under the full obligations of the Cyber Resilience Act.
- The client publisher distributes the list of recognized certification bodies, revocation lists, and country profiles through its own signed channel (for example with the program package). Store servers MUST NOT vouch for them.

## B1.2 Badges Shown by the Client

| Badge | Condition | Where visible |
| --- | --- | --- |
| Managed | The server is registered by policy | Server list |
| Domain confirmed | Valid TLS and an attestation `domain`, or a DNS record containing the server ID | Server list |
| Publisher confirmed | Valid attestation `publisher` from a recognized certification body | Server list, product page |
| Automatically checked | Valid attestation `content-scan` for exactly the installed release | Product page, library |
| Manually reviewed | Valid attestation `manual-review` for exactly the installed release | Product page, library |
| Unknown | None of the above | Server list, with a warning |
| Key changed | Root changed without a valid transition | Server list, red, downloads blocked |

**Rules**

1. A badge results only from verified signatures, never from text sent by a server.
2. Expired or revoked attestations produce no badge. The client synchronizes revocation lists at least daily.
3. A new release without a new attestation loses the release badges; the publisher badge remains.
4. If an unconfirmed server name resembles a confirmed publisher (for example "Micros0ft"), the client shows the domain and a warning instead of the name.
5. Seal texts are worded narrowly: "Publisher confirmed on … by …", never "safe". A click shows the certification body, date, and criteria.

Badges are never derived from ratings ([Section 16.1](16-feedback.md#161-principles)).

## B1.3 Verifying Independently

Every attestation and every manifest is plain JSON with an Ed25519 signature. The reference client offers `fsip verify <app>`, `fsip manifest show <app>`, and `fsip attest show <app>`. The specification includes instructions on how to verify this without a client, using standard tools.
