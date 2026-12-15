# Governance

This document describes how the FSIP project makes decisions. It is intentionally short
and will grow with the community.

## Roles

- **Users and contributors**: anyone who uses FSIP, opens issues, reviews or submits pull
  requests.
- **Maintainers**: people with merge rights. They review and merge changes, triage issues,
  handle security reports and cut releases. Maintainers are listed in the repository's
  `CODEOWNERS` file or, until it exists, in the GitHub team that owns the repository.

New maintainers are nominated by an existing maintainer after sustained, high-quality
contributions and confirmed by lazy consensus of the maintainers (no objection within
seven days). Maintainers who are inactive for twelve months may be moved to emeritus
status.

## Decision making

- Most decisions are made in issues and pull requests by **lazy consensus**: a change
  with at least one maintainer approval and no unresolved objection can be merged.
- **Specification changes** follow the process in [CONTRIBUTING.md](CONTRIBUTING.md#changing-the-specification):
  proposal issue, discussion, pull request with a changelog entry, approval by a
  maintainer who is not the author. Changes to the trust model, signed metadata formats
  or wire compatibility need approval by two maintainers.
- If consensus cannot be reached, the maintainers decide by simple majority. The
  discussion and the outcome are recorded in the issue.

## Specification versions

- The specification is versioned by date: **"Draft YYYY-MM"** (for example
  "Draft 2027-01"). Each draft is a tagged snapshot of `docs/spec/` with its changelog.
- Within a draft, editorial changes may be made at any time. Normative changes are
  collected in the changelog and released as the next draft.
- After the first stable version, normative changes require a new version and must
  state their compatibility impact. Clients and servers negotiate versions as described
  in the specification.
- The reference implementation uses Semantic Versioning (`0.y.z` until the first stable
  specification). Its README states which draft it implements.

## Profiles

Optional functionality is specified as **profiles** with a name and a major version
(for example `admin@1`, `look@1`, `country@1`). A profile version is immutable once
released: incompatible changes create a new major version (`look@2`); compatible
additions are documented in the changelog. Servers advertise the profiles they support,
and clients ignore profiles they do not know.

## Extensions

Fields, values, profiles and media types that are not part of the specification use the
**`x-` namespace**, for example `x-example-org-badge`. Implementations must ignore
`x-` extensions they do not understand and must not require them for interoperability.
To make an extension standard, propose it through the specification change process;
once accepted it gets a name without the `x-` prefix.

## Trademark

"FSIP" and "Federated Store Interface Protocol" refer to this project. You may use the
names to state that your software implements or is compatible with FSIP, provided it
does so faithfully. Do not use the names in a way that suggests endorsement by the
project, or for products that change the protocol incompatibly.

## Changes to this document

Changes to this document follow the same process as normative specification changes.
