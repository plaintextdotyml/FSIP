> **Hinweis:** Dies ist der deutsche Arbeitsentwurf der Spezifikation (Stand Entwurf 2027-01, 14.12.2026). Maßgeblich ist die englische Fassung unter [`docs/spec/`](../spec/README.md); diese deutsche Fassung wird nicht mehr gepflegt und kann veraltet sein.

# FSIP-Spezifikation – Entwurf 2027-01

Diese Spezifikation definiert die Schnittstellen, über die ein FSIP-Client Inhalte von beliebigen FSIP-Servern findet, anzeigt, lädt, installiert und aktualisiert. Teil A ist das Protokoll selbst. Teil B beschreibt das Ökosystem um das Protokoll. Teil C legt fest, wie ein konformer Client aufgebaut sein muss, Teil D dasselbe für Server. Das Protokoll heißt FSIP (Federated Store Interface Protocol). Alle Bezeichner verwenden fsip. Das Konzept dahinter steht im Dokument „Store-Protokoll – Gesamtkonzept v0.2“.

**Rahmen dieser Fassung (entschieden am 11.12.2026)**

- **Lizenz:** Spezifikation und Code unter Apache 2.0, Dokumentation unter CC BY 4.0.
- **Prüfstelle:** Das Protokoll legt nur das Format der Nachweise fest (A11). Eine eigene Prüfstelle betreibt der Herausgeber vorerst nicht.
- **Referenz-Implementierung:** in Rust, Client mit Tauri für Windows, macOS und Linux. Android folgt später, einen iOS-Client gibt es nicht.
- **Länderprofile:** zum Start nur Deutschland (B4), weitere später als eigene Dateien.
  *(Änderung 2027-01-I)* Elf Profile im Format `country@1` als **Entwurf** (EU, DE, FR, ES, IT, GB, US, CA, MX, JP, RU), signiert vom Herausgeber des Clients. Keine Rechtsberatung; Grundsatz „angeboten, nicht erzwungen“ (B4).

## A1 Grundsätze

FSIP ist ein Baukasten: Die Spezifikation legt Schnittstellen und Datenformate fest. Wie ein Server intern arbeitet, legt sie nicht fest. Pflichten gibt es nur dort, wo sonst Sicherheit oder Verständigung brechen würden.

**Pflicht-Wörter** (nach RFC 2119 / RFC 8174, nur in Großbuchstaben verbindlich):

| Wort | Bedeutung |
| --- | --- |
| MUSS / DARF NICHT | Ohne das ist eine Implementierung nicht konform |
| SOLL / SOLL NICHT | Abweichen nur mit gutem Grund und verstandenen Folgen |
| KANN | Frei wählbar; wer es anbietet, MUSS es wie beschrieben umsetzen |

**Rollen**

- **Server:** stellt Inhalte über die Endpunkte aus A3 bereit. Kann ganz statisch sein (nur Dateien) oder ein Backend haben.
- **Client:** findet Server, zeigt Inhalte an, lädt, prüft, installiert. Er ist die einzige Oberfläche.
- **Identity-Provider:** führt die Anmeldung durch. Das kann der Server selbst sein oder ein externer Dienst (Uni, Firma, Apple, Google).
- **Zahlungsdienstleister:** nimmt Zahlungen entgegen. Nie der Client, nie der Herausgeber der Spezifikation.

**Allgemeine Regeln**

1. Transport ist HTTPS mit TLS 1.3. HTTP DARF der Client nur für `localhost` und private Netze nutzen, und nur wenn die Policy es erlaubt.
2. Alle Metadaten sind JSON (RFC 8259) in UTF-8. Server SOLLEN mit Brotli, zstd oder gzip komprimieren.
3. Zeitangaben sind RFC 3339 in UTC. Sprachen sind BCP-47-Tags.
4. Unbekannte Felder MUSS der Client ignorieren. Unbekannte Werte in Aufzählungen MUSS er als „nicht unterstützt“ behandeln, ohne abzubrechen.
5. Jede signierte Datei ist eine DSSE-Hülle (Dead Simple Signing Envelope): Sie enthält die Bytes des JSON-Inhalts unverändert in Base64 und daneben die Signaturen. Signiert werden so immer Bytes, nie geparstes JSON. Signaturverfahren ist Ed25519, die Schlüssel-ID ist der SHA-256 der rohen 32 Bytes des öffentlichen Schlüssels als reines Hex: 64 Zeichen in Kleinbuchstaben, ohne Präfix. Jede Dateiart hat einen festen payloadType der Form application/vnd.fsip.\<art>+json (server, root, timestamp, snapshot, catalog, item, releases, manifest, layout, strings, search-index, entitlements, keys; *(Änderung 2027-01-H)* look; *(Änderung 2027-01-J)* news, post). Nachweise (A11) tragen stattdessen den in-toto-Standardtyp application/vnd.in-toto+json. Der Client MUSS den payloadType prüfen, damit keine Dateiart als andere untergeschoben werden kann. Hashes stehen im JSON als sha256: plus 64 Hex-Zeichen in Kleinbuchstaben, in Pfaden nur die Hex-Zeichen.
6. Kein Endpunkt DARF HTML, Skripte oder Stylesheets an den Client liefern, die der Client darstellt oder ausführt.
7. Identifikatoren für Inhalte sind vom Server frei wählbar, MÜSSEN aber stabil bleiben. Empfohlen ist Reverse-DNS (`de.firma.tool`).

**Versionierung:** Die Spezifikation trägt ein Datum als Version (`2027-01`). Jede Fassung wird mindestens 24 Monate unterstützt. Module haben eigene Versionen (`commerce@1`). Neue Felder sind rückwärtskompatibel, Entfernen oder Umdeuten erfordert eine neue Hauptfassung.

## A2 Profile

Ein Server setzt nur die Profile um, die sein Angebot braucht. Er nennt sie im Server-Manifest unter `profiles`. Nur `core` ist für jeden Server Pflicht.

| Profil | Wozu | Voraussetzung | Statisch möglich |
| --- | --- | --- | --- |
| `core` | Server beschreiben, Katalog, Releases, Datenstücke, Status | – | Ja |
| `auth` | Anmeldung für nicht öffentliche Inhalte | `core` | Nein, braucht Authorization Server und Backend |
| `entitlements` | Wer was laden, ansehen oder streamen darf | `auth` | Nein |
| `realms` | Katalog und Produktseiten nur für angemeldete Konten (in dieser Fassung nur der Bereich `members`, A17) | `auth` | Dateien ja, Zugriffsprüfung nein |
| `commerce` | Angebote, Bestellungen, Widerruf | `entitlements` | Nein |
| `redeem` | Lizenzschlüssel und Gutscheine einlösen | `entitlements` | Nein |
| `feedback` | Bewertungen von Nutzern (A16). *(Änderung 2027-01-J, J3)* Stufe 1: Bewertung ohne Text; Stufe 2: Texte, Moderation | `auth` | Nein |
| `notices` | Hinweise an Konten (A16) *(Änderung 2027-01-J3)* | `auth` | Nein |
| `spaces` | Zugangsbereiche (A17) *(Änderung 2027-01-J2)* | `core`; Stufe „Server“ dazu `redeem` | Stufe „statisch“ ja |
| `device` | Rechte je Gerät (A17) *(Änderung 2027-01-J2)* | `redeem` | Nein |
| `feeds` | Persönliche Listen wie „Für deine Kurse“ (*(Änderung 2027-01-J)* nicht News; News siehe A6 „News“) | `auth` | Nein |
| `search` | Suche auf dem Server statt lokalem Index | `core` | Nein |
| `changes` | Nur Änderungen seit einer Version abrufen | `core` | Nein |
| `live` | Live-Hinweise per Server-Sent Events | `core` | Nein |
| `health` | Ausführlicher Zustand einzelner Dienste | `core` | Nein |
| `reports` | Inhalte melden (Rechtsverletzungen) | `core` | Nein |
| `cloud_saves` | Spielstände und Einstellungen synchronisieren | `auth` | Nein |
| `telemetry` | Absturzberichte und Messwerte nach Zustimmung | `core` | Nein |
| `admin` | Verwaltung: signierte Dateien hochladen, veröffentlichen, Konten und Meldungen bearbeiten (A14). Nie im Server-Manifest genannt *(Änderung 2027-01-F)* | `core` | Nein |
| `look` | Gestaltung des Stores: Farben, Flächen, Schrift, Kacheln, Medien, Bewegung (A15). Nur unter `profiles`, nie unter `requires` *(Änderung 2027-01-H)* | `core` | Ja |

**Typische Kombinationen**

| Anbieter | Profile |
| --- | --- |
| Indie, kostenlos | `core` |
| Indie, kostenpflichtig | `core`, `auth`, `entitlements`, `commerce`, `redeem` |
| Universität | `core`, `auth`, `entitlements`, `feeds`, `search` |
| Firma | `core`, `auth`, `entitlements`, `live`, `health` |
| Große Plattform | alle außer je nach Bedarf `telemetry` |

Wer Inhalte Dritter in der EU anbietet, braucht rechtlich ein Meldeverfahren und SOLL deshalb `reports` umsetzen (siehe A10). Ein Client MUSS `core` verstehen. Alle anderen Profile KANN er unterstützen. Nennt ein Server in `requires` ein Profil, das der Client nicht kennt, zeigt der Client den Server als „nicht unterstützt“ an. Nennt er es nur unter `profiles`, blendet der Client die dazugehörigen Funktionen einfach aus.

*(Änderung 2027-01-J1)* **Grundregel:** Ein vollständiger FSIP-Client unterstützt alle Profile dieser Spezifikation; optional sind Profile nur für Stores. `x-`-Erweiterungen sind nie erforderlich. Ein Client, der nicht alle Profile umsetzt, ist ein eingeschränkter Client und nennt das. Die Referenz-Implementierung ist ein vollständiger Client (offene Profile stehen dort unter „Grenzen“).

## A3 Endpunktkatalog

Fest vorgegeben ist nur `/.well-known/fsip.json`. Alle anderen Basisadressen nennt der Server im Manifest unter `endpoints`; die Pfade unter einer Basisadresse sind fest. Basisadressen: `{pub}` öffentlich und cachebar (Standard `/fsip/pub`), `{me}` persönlich und nur mit Anmeldung (`/fsip/me`), `{chunks}` Datenstücke (`/fsip/chunks`, darf auf einem CDN liegen), `{as}` der Authorization Server des Servers (aus dessen OpenID-Connect-Discovery).

Dateien mit `{hash}` im Namen sind inhaltsadressiert: Der Name ist der SHA-256 der ausgelieferten Bytes in Hex. Sie ändern sich nie und SOLLEN mit `Cache-Control: immutable` ausgeliefert werden. Den aktuellen Namen findet der Client über den Snapshot. Alle `POST`-Endpunkte mit Wirkung MÜSSEN den Header `Idempotency-Key` annehmen und bei Wiederholung dieselbe Antwort liefern.

| Endpunkt | Zweck | Profil | Pflicht |
| --- | --- | --- | --- |
| `GET /.well-known/fsip.json` | Server-Manifest (DSSE-Hülle): Name, Icon, Profile, Basisadressen, Anmeldung, Rechtsangaben | `core` | MUSS |
| `GET {pub}/root/{n}.json` | Wurzel des Vertrauens, fortlaufend nummeriert ab 1 | `core` | MUSS |
| `GET {pub}/timestamp.json` | Aktueller Snapshot, Status, Wartung, Nachricht des Tages; kurz cachebar | `core` | MUSS |
| `GET {pub}/snapshot/{hash}.json` | Verzeichnis aller aktuellen Dateien mit Hash und Version | `core` | MUSS |
| `GET {pub}/catalog/{hash}.json` | Katalog-Teil: Einträge, Kategorien, Filter | `core` | MUSS |
| `GET {pub}/items/{hash}.json` | Produktseite eines Eintrags | `core` | MUSS |
| `GET {pub}/releases/{hash}.json` | Releases, Kanäle, Update-Regeln, Changelog eines Eintrags | `core` | MUSS für Einträge mit Dateien |
| `GET {pub}/manifests/{hash}.json` | Release-Manifest: Dateien, Datenstücke, Installationsschritte | `core` | MUSS für Einträge mit Dateien |
| `GET {chunks}/{hash}` | Ein Datenstück | `core` | MUSS für Einträge mit Dateien |
| `GET {pub}/assets/{hash}` | Bilder und Videos | `core` | MUSS, wenn referenziert |
| `GET {pub}/layout/{hash}.json` | Startseiten-Layout | `core` | KANN |
| `GET {pub}/strings/{hash}.json` | Übersetzungen je Sprache | `core` | KANN |
| `GET {pub}/look/{hash}.json` | Gestaltung des Stores (A15) *(Änderung 2027-01-H)* | `look` | KANN |
| `GET {pub}/search-index/{hash}.json` | Suchdaten für lokale Suche | `core` | SOLL ohne `search` |
| OpenID Connect Discovery, Authorization, Token, Revocation | Anmeldung, Erneuerung, Abmelden | `auth` | MUSS |
| `POST {as}/token` mit Token Exchange (RFC 8693) | Token gegen Anmeldung des Betriebssystems (Windows WAM, macOS Platform SSO) | `auth` | MUSS bei Methode `os_sso` |
| `POST {as}/negotiate/token` | Token per Kerberos (Windows-Anmeldung im Firmennetz) | `auth` | MUSS bei `os_sso` mit Kerberos |
| `POST {as}/token` mit Client-Zertifikat | Token per Smartcard oder Gerätezertifikat (RFC 8705) | `auth` | MUSS bei Methode `mtls` |
| `GET {me}/session` | Wer bin ich, Gruppen, Ablauf der Sitzung | `auth` | MUSS |
| `GET {me}/entitlements` | Signierte Liste der Berechtigungen | `entitlements` | MUSS |
| `POST {me}/redeem` | Schlüssel oder Gutschein einlösen | `redeem` | MUSS |
| *(Änderung 2027-01-J)* `GET {pub}/feedback/summary?items=<id>,…` | Zusammenfassungen der Bewertungen, höchstens 50 Inhalte | `feedback` | MUSS |
| *(Änderung 2027-01-J)* `GET`/`PUT`/`DELETE {me}/feedback/items/{item}/mine`, `POST {me}/feedback/erase` | Eigene Bewertung lesen, setzen, löschen; alle eigenen Bewertungen löschen | `feedback` | MUSS |
| `GET {pub}/offers/{id}` | Angebot: Preis, Verkäufer, Rechtstexte | `commerce` | MUSS |
| `POST {me}/orders` | Bestellung anlegen | `commerce` | MUSS |
| `POST {me}/orders/{id}/confirm` | Verbindlich bestellen, Zahlweg erhalten | `commerce` | MUSS |
| `GET {me}/orders`, `GET {me}/orders/{id}` | Bestellhistorie und Status | `commerce` | MUSS |
| `POST {me}/orders/{id}/withdraw` | Vertrag widerrufen | `commerce` | MUSS bei Verbrauchern in der EU |
| `GET {me}/subscriptions`, `POST {me}/subscriptions/{id}/cancel` | Abos ansehen und kündigen | `commerce` | MUSS, wenn Abos angeboten werden |
| `GET {me}/feeds/{id}` | Persönliche Liste (nur IDs) | `feeds` | MUSS |
| `GET {pub}/search` | Suche mit Filtern und Cursor | `search` | MUSS |
| `GET {pub}/changes?since={version}` | Änderungen seit einer Snapshot-Version | `changes` | MUSS |
| `GET {pub}/events` | Öffentliche Live-Hinweise (Server-Sent Events) | `live` | MUSS |
| `GET {me}/events` | Persönliche Live-Hinweise (Server-Sent Events) | `live` | MUSS, wenn `auth` vorhanden |
| `GET {pub}/health` | Zustand der einzelnen Dienste | `health` | MUSS |
| `POST {pub}/reports`, `GET {pub}/reports/{id}` | Inhalt melden, Stand der Meldung | `reports` | MUSS |
| `GET {me}/saves/{item}`, `GET`/`PUT`/`DELETE {me}/saves/{item}/{slot}`, `GET`/`PUT {me}/saves/{item}/chunks/{hash}` | Spielstände auflisten, laden, speichern, löschen; deren Datenstücke (A11) | `cloud_saves` | MUSS |
| `POST` an die im Manifest genannte Adresse | Absturzberichte, Messwerte | `telemetry` | MUSS |
| GET {pub}/snapshot-node/{hash}.json, GET {pub}/snapshot-delta/{hash}.json | Knoten und Änderungen des Snapshot-Baums (A6) | core | MUSS bei fanout ungleich leer |
| GET {me}/entitlements/items/{hash} | Liste der Berechtigungen zum signierten Kopf | entitlements | MUSS |
| GET {me}/keys/{item} | Schlüssel für verschlüsselte Datenstücke | entitlements | MUSS, wenn geschützte Inhalte angeboten werden |
| POST {me}/chunk-grant | Kurzlebiges Zugriffszeichen für das CDN | entitlements | KANN |

**Der „Ping“ für die Serverliste** ist kein eigener Endpunkt. Der Client fragt `fsip.json` und `timestamp.json` mit `If-None-Match` ab. Name und Icon stehen im Manifest, Status, Wartung und Nachricht des Tages im Timestamp. Das funktioniert auch bei rein statischen Servern.

**Anmeldung:** FSIP nutzt die Endpunkte des Authorization Servers nach OAuth 2.0 und OpenID Connect und definiert nur, was dort fehlt (siehe A5).

*(Änderung 2027-01-E)* **`{pub}` ist immer öffentlich.** Ein Server DARF für keine Adresse unter `{pub}` eine Anmeldung verlangen. Dateien, die nur angemeldete Konten sehen sollen, liegen unter der Basisadresse `{realms}` (Standard `/fsip/realms`, darf auf einem CDN liegen), in dieser Fassung nur unter `{realms}/members/`. Persönliche, pro Konto erzeugte Antworten liegen wie bisher unter `{me}`. Neu unter `{me}`: `POST {me}/realm-grant` und `GET {me}/realm-pointer` (A6 „Bereich für Angemeldete“).

Ohne Anmeldung erreichbar sein MÜSSEN: `/.well-known/fsip.json`, `{pub}/root/{n}.json`, `{pub}/timestamp.json`, die im Manifest genannten Bilder unter `{pub}/assets/` und, wenn angeboten, `{pub}/reports` und `{pub}/health`.

## A4 Discovery, Vertrauen und Versionen

### Server-Manifest

Inhalt der DSSE-Hülle unter `/.well-known/fsip.json` (Typ `application/vnd.fsip.server+json`):

```json
{
  "fsip": ["2027-01"],
  "version": 14,
  "server": {
    "name": {"de": "Firma Apps", "en": "Company Apps"},
    "icon": "sha256:…", "publisher": "Firma GmbH",
    "homepage": "https://firma.de", "account_url": "https://konto.firma.de"
  },
  "id": "sha256:<hash von root/1.json>",
  "profiles": {"core": 1, "auth": 1, "entitlements": 1, "live": 1},
  "requires": ["core@1", "auth@1"],
  "endpoints": {"pub": "/fsip/pub", "me": "/fsip/me",
                "chunks": "https://cdn.firma.de/fsip"},
  "auth": {"issuer": "https://login.firma.de",
           "methods": ["oidc", "os_sso"],
           "required_for": "all"},
  "access": "org_only",
  "content_kinds": ["app", "document", "collection"],
  "legal": { "…": "siehe A10" }
}
```

- Der Client MUSS mit `fsip` die höchste gemeinsame Fassung wählen und sie bei jeder Anfrage an dynamische Endpunkte im Header `FSIP-Version` mitsenden. Ohne gemeinsame Fassung zeigt er „Dieser Server braucht eine andere Client-Version“.
- `requires`: Profile und Fassungen, die ein Client verstehen MUSS, um den Server zu nutzen. Eine Mindestversion eines bestimmten Clients gibt es nicht.
- `auth.issuer`: der Authorization Server dieses FSIP-Servers (siehe A5). `auth.required_for`: `none`, `some` (einzelne Inhalte brauchen Anmeldung oder Kauf) oder `all`.
- `access`: `public`, `public_login`, `invite`, `org_external`, `org_only`. Der Client zeigt das an, durchgesetzt wird es vom Server.
- Das Manifest MUSS mit der Rolle `targets` signiert sein. Der Client prüft es erst, nachdem er die Root geprüft hat.
- *(Änderung 2027-01-E)* `delivery` (KANN), z. B. `"delivery": {"max_parallel": 8, "range": true}`:
  - `delivery.max_parallel` (1 bis 32): Höchstzahl gleichzeitiger Abrufe eines Clients je Host unter `{chunks}`, `{pub}` und `{realms}`. Der Client DARF diese Zahl nicht überschreiten. Fehlt der Wert, DARF er höchstens 4 gleichzeitige Abrufe je Host ausführen.
  - `delivery.range` (Standard `false`): `true` sagt zu, dass `{chunks}` Bereichsanfragen (RFC 9110, `Range: bytes`) beantwortet. Server SOLLEN das anbieten.
- *(Änderung 2027-01-E)* `catalog_access`: `public` (Standard) oder `login`. Bei `login` hat der Server keinen öffentlichen Katalog; der öffentliche Snapshot bleibt Pflicht und ist dann leer. Der Server MUSS `realms@1` und `auth@1` in `requires` nennen, `auth.required_for` MUSS `all` sein und `access` DARF NICHT `public` sein. Auch dann MUSS das Manifest `server.name`, `auth` und, wo A10 es verlangt, `legal` enthalten.
- *(Änderung 2027-01-E)* `endpoints.realms`: Basisadresse `{realms}`. `realms.delivery`: `token` oder `grant` (A7 „Abruf geschützter Dateien“). Bietet ein Server den Bereich neben einem öffentlichen Katalog an, nennt er `realms` nur unter `profiles`.

### Vertrauenskette (nach The Update Framework)

| Rolle | Signiert | Schlüssel | Gültigkeit (Empfehlung) |
| --- | --- | --- | --- |
| `root` | Alle Rollen-Schlüssel mit Schwellen, Delegationen, Umzug | Offline, mehrere Personen, Schwelle z. B. 2 von 3 | 1 Jahr |
| `targets` | Server-Manifest, Katalog, Produktseiten, Release-Listen, Release-Manifeste, Layout, Übersetzungen, Suchdaten | Im Build-System oder online | keine eigene, Aktualität über Snapshot (A6) |
| `snapshot` | Verzeichnis aller aktuellen `targets`-Dateien mit Version | Online | 7 Tage |
| `timestamp` | Aktuellen Snapshot, Status, Nachricht des Tages | Online | 1 Tag |
| `entitlements` | Berechtigungslisten | Online im Backend | 1 Tag |

*(Änderung 2027-01-F)* **Online-Rollen:** `timestamp` und `snapshot` sind Online-Rollen. Ihre Schlüssel DÜRFEN auf dem Server liegen, der die Dateien ausliefert, damit er den Timestamp ohne Zutun des Betreibers erneuert (A14 „Online-Rollen auf dem Server“). Eine Rolle KANN dafür mehrere Schlüssel mit Schwelle 1 haben (Schlüssel des Betreibers und Schlüssel des Servers). `root`, `targets` und Herausgeber-Schlüssel DÜRFEN NICHT auf dem ausliefernden Server liegen; ein Server mit diesen Schlüsseln ist kein Fehler des Protokolls, hebt aber den Schutz aus A12 auf.

Die Root-Datei listet für jede Rolle Schlüssel-IDs, öffentliche Schlüssel und die Schwelle (wie viele Signaturen nötig sind). Sie KANN außerdem `targets` für einzelne Inhalte an Herausgeber-Schlüssel delegieren. Dann MÜSSEN deren Release-Manifeste zusätzlich vom delegierten Schlüssel signiert sein. Ein gehackter Server kann so keine fremden Builds unterschieben. Die Root-Datei MUSS außerdem origins nennen, also die Domains, unter denen der Server auftreten darf. Der Client MUSS prüfen, dass die Adresse der geladenen Visitenkarte darin steht. So kann niemand die signierten Dateien eines fremden Servers unter eigener Domain ausgeben.

Aufbau der Root-Datei (Inhalt der DSSE-Hülle unter `{pub}/root/{n}.json`, Typ `application/vnd.fsip.root+json`, Schlüssel-IDs gekürzt):

```json
{"version": 3, "expires": "2027-12-01T00:00:00Z",
 "keys": {
   "4e1f…c2": {"alg": "ed25519", "public": "pUXui/QEpiS0Vfh8iL4ddQ7GFNpn6UOs1SkH/w0jZZY="},
   "9b07…11": {"alg": "ed25519", "public": "…"}, …},
 "roles": {
   "root":         {"keyids": ["4e1f…c2", "9b07…11", "d3a8…5e"], "threshold": 2},
   "targets":      {"keyids": ["7c55…a0"], "threshold": 1},
   "snapshot":     {"keyids": ["0f92…7d"], "threshold": 1},
   "timestamp":    {"keyids": ["0f92…7d"], "threshold": 1},
   "entitlements": {"keyids": ["a61b…44"], "threshold": 1}},
 "delegations": [{"name": "Indie Studio", "keyids": ["e8d0…3b"], "threshold": 1,
                  "items": ["de.indie.game"]}],
 "origins": ["firma.de", "apps.firma.de"]}
```

- `version` beginnt bei 1 und steigt mit jeder Fassung um genau 1. `expires` ist Pflicht.
- `keys`: Schlüssel-ID → `{alg, public}`. `alg` ist `ed25519`. `public` ist der rohe 32-Byte-Schlüssel in Base64 (Standard-Alphabet mit Auffüllung). Der Client MUSS prüfen, dass die Schlüssel-ID der SHA-256 dieser 32 Bytes ist (A1).
- `roles`: `root`, `targets`, `snapshot` und `timestamp` MUSS jede Root-Datei nennen, `entitlements` nur Server mit Profil `entitlements`. Jede Rolle hat `keyids` (nur IDs aus `keys`) und `threshold` (mindestens 1, höchstens die Zahl der `keyids`).
- `delegations` (KANN): je Eintrag `name`, `keyids`, `threshold` und `items` (Item-IDs). Ein Inhalt DARF in höchstens einer Delegation stehen.
- `origins`: Hostnamen in Kleinbuchstaben, ohne Schema und Pfad, optional mit Port. Mindestens einer.

### Erster Kontakt

Die Server-ID ist der SHA-256 des Inhalts (payload, nicht der Hülle) von `root/1.json`. Sie ändert sich nie, auch nicht bei neuen Root-Fassungen.

1. Der Client lädt `fsip.json`, liest daraus `id` und lädt `root/1.json`.
2. Er MUSS prüfen, dass der Hash von `root/1.json` gleich `id` ist und die Datei von ihrer eigenen Root-Schwelle signiert ist.
3. Er MUSS die Server-ID aus einer unabhängigen Quelle bestätigen, wenn eine verfügbar ist: Policy, signiertes Server-Verzeichnis, Offline-Paket mit bekannter ID oder DNS-Eintrag `_fsip.<domain>` (TXT) mit DNSSEC.
4. Gibt es keine solche Quelle, zeigt der Client die ID als „unbestätigt“ an und merkt sie sich (wie bei SSH). Ab dann ist jede Abweichung ein Alarm.
5. Danach folgt die Aktualisierung wie unten.

### Links auf Server und Inhalte *(Änderung 2027-01-J)*

1. Ein FSIP-Link hat die Form `fsip://<host>[:<port>]/<aktion>[?sid=<server-id>][#<geheimnis>]`. `<host>` ist der Host, unter dem der Client `https://<host>[:<port>]/.well-known/fsip.json` lädt. Aktionen: `store` (oder leer): Store anzeigen, ist er nicht eingetragen, das Hinzufügen anbieten; `item/<item-id>`: Produktseite anzeigen; `unlock`: Zugang anbieten. `<geheimnis>` ist `c1.<Code>` (Einlösecode, A8) oder, reserviert für `spaces@1`, `s1.<43 Zeichen base64url>`.
2. `sid` (KANN) ist die Server-ID als 64 Hex-Zeichen. Weicht die Server-ID des Servers davon ab, MUSS der Client abbrechen. Eine passende `sid` ist **keine** unabhängige Bestätigung nach „Erster Kontakt“ Nr. 3 und DARF den Stand „unbestätigt“ nicht ändern.
3. Ein Link ist höchstens 1.024 Zeichen lang. Der Client MUSS Links ablehnen, die Benutzerangaben (`user@`), Leerraum, Steuerzeichen, unsichtbare Formatzeichen, Prozent-Kodierung im Host, einen anderen Aufbau oder eine unbekannte Fassung des Geheimnisses enthalten. Eine unbekannte Aktion behandelt er wie `store`. Hosts mit Zeichen außerhalb von ASCII zeigt er in der Punycode-Form.
4. Ein Link ist eine Bitte, etwas zu öffnen. Der Client DARF aus einem Link heraus ohne ausdrückliche Bestätigung des Nutzers weder einen Server kontaktieren, der nicht in der Serverliste steht, noch einen Server hinzufügen oder einen Code einlösen. Er DARF aus einem Link heraus nie eine Anmeldung, eine Bestellung, eine Installation oder einen Programmstart auslösen.
5. Vor dem ersten Netzkontakt MUSS der Client den Host aus dem Link und die gewünschte Handlung anzeigen. Vor dem Hinzufügen MUSS er Name, Host, Fingerabdruck und Bestätigungsstand der Server-ID aus den geprüften Daten anzeigen. Kommen mehrere Links schnell nacheinander, zeigt er einen nach dem anderen; er SOLL höchstens einige wenige vorhalten und weitere verwerfen.
6. Ein FSIP-Link trägt nie Token. Kein Server und kein Client DARF `fsip:`-Adressen als Rücksprung einer Anmeldung oder Zahlung verwenden (A5, A8).
7. Geheimnisse aus Links DARF der Client nicht protokollieren und nur so lange im Arbeitsspeicher halten, bis der Vorgang abgeschlossen oder abgebrochen ist.
8. Es gilt die Zonenregel (C2 Nr. 6): Ein Link auf einen Host im lokalen Netz wird nur geöffnet, wenn die Policy es erlaubt.

### Aktualisierung (feste Reihenfolge)

1. **Root:** `root/{n+1}.json` laden, bis der Server mit 404 antwortet. Nur 404 beendet die Kette. 401, 403, 5xx, eine zu große Antwort oder ein Netzfehler sind ein Fehler: Der Client MUSS den Abgleich als gescheitert werten, „Schlüsselprüfung nicht möglich“ anzeigen und neue Downloads verweigern, bis die Kette wieder vollständig geprüft ist. Jede neue Fassung MUSS sowohl von der Schwelle der vorherigen als auch von ihrer eigenen Schwelle signiert sein, und `version` MUSS genau um 1 steigen.
2. **Timestamp:** Signatur mit `timestamp`-Schlüsseln, `version` nicht kleiner als gespeichert, nicht abgelaufen.
3. **Snapshot:** Hash wie im Timestamp angegeben, Signatur mit `snapshot`-Schlüsseln, `version` nicht kleiner, nicht abgelaufen.
4. **Targets-Dateien:** Hash wie im Snapshot angegeben UND Signatur mit `targets`-Schlüsseln (bei Delegation zusätzlich Herausgeber-Schlüssel). Die `version` je Datei DARF nicht sinken.
5. **Datenstücke:** Hash wie im Release-Manifest.
*(Änderung 2027-01-E)* **Bereich für Angemeldete** (nur angemeldet, nur mit Profil `realms`), nach Schritt 4:

6. **Bereichs-Snapshot:** Zeiger aus dem geprüften Timestamp (`realms.members`), ersatzweise aus dem geprüften Zeiger von `{me}/realm-pointer`. Hash wie im Zeiger, Signatur der Rolle `snapshot`, `realm` gleich `members`, `version` gleich der im Zeiger und nicht kleiner als gespeichert, nicht abgelaufen.
7. **Dateien des Bereichs:** wie Schritt 4, mit eigenem Höchststand je Name.
8. **Datenstücke:** Hash wie im Release-Manifest.

Scheitert ein Schritt ab 6, bleibt der öffentliche Baum unberührt.

Scheitert ein Schritt, verwirft der Client alles ab diesem Schritt und behält den letzten geprüften Stand. Ist `timestamp` oder `snapshot` abgelaufen und es gibt keine neue Fassung, MUSS er neue Downloads verweigern. Installierte Inhalte bleiben nutzbar. Ein abgelaufenes `root` wird nur durch eine neue Root-Fassung behoben.

**Umzug auf eine neue Domain:** Das Manifest am alten Ort nennt `moved_to`. Der Client folgt nur, wenn am neuen Ort dieselbe Server-ID gilt und die neue Domain in den origins einer gültigen Root-Fassung steht. Den Umzug genehmigt damit die Root-Schwelle, nicht der Online-Schlüssel.

### Timestamp

```json
{"version": 8812, "expires": "2026-12-12T10:00:00Z",
 "server_time": "2026-12-11T10:00:00Z",
 "snapshot": {"hash": "sha256:…", "version": 8812},
 "status": "ok",
 "motd": {"de": "Neue Version von Tool X"},
 "maintenance": {"from": "2026-12-20T22:00:00Z", "to": "2026-12-21T02:00:00Z"},
 "poll": {"min_seconds": 300, "max_seconds": 900}}
```

`status` ist `ok`, `degraded` oder `maintenance`. Pflicht-Updates stehen nicht hier, sondern in der Release-Liste (A7), weil sie pro Inhalt gelten und mit `targets` signiert sind.
*(Änderung 2027-01-E)* Neue Felder (Beispiel):

```json
{"version": 8812, "expires": "2026-12-13T10:00:00Z",
 "server_time": "2026-12-12T10:00:00Z",
 "snapshot": {"hash": "sha256:…", "version": 8812},
 "root_version": 3, "manifest_version": 15,
 "realms": {"members": {"hash": "sha256:…", "version": 412}},
 "advisory": {"level": "security", "since": "2026-12-10T09:00:00Z"},
 "status": "ok",
 "poll": {"min_seconds": 300, "max_seconds": 900, "background_seconds": 21600}}
```

- `root_version`: die aktuelle Root-Fassung. Ist sie höher als die geprüfte und lässt sich die fehlende Fassung nicht laden, MUSS der Client den Abgleich als gescheitert werten und neue Downloads verweigern.
- `manifest_version`: Der Client MUSS ein Server-Manifest ablehnen, dessen `version` kleiner ist.
- `poll.background_seconds` (KANN): Mindestabstand für Abfragen von Clients, die den Server nicht im Vordergrund zeigen. Der Client MUSS den größeren Wert aus dieser Angabe und seinem eigenen Abstand nehmen. Werte unter 3.600 behandelt er als 3.600, Werte über 604.800 als 604.800.
- `realms.members` (SOLL bei Profil `realms`): Zeiger auf den Bereichs-Snapshot. Damit ist öffentlich sichtbar, dass und wann sich der Bereich ändert, nicht was. Ein Server, der auch das verbergen will, lässt das Feld weg und liefert unter `GET {me}/realm-pointer` eine DSSE-Hülle der Rolle `timestamp` (Typ `application/vnd.fsip.realm-pointer+json`) mit `{"realm": "members", "snapshot": {"hash", "version"}, "expires", "server_time"}`. Sie ist für alle Konten gleich. Andere Bereichs-IDs sind reserviert; der Client MUSS sie ignorieren.
- `advisory` (KANN): `level` ist `security`. Der Server sagt damit, dass es seit `since` sicherheitsrelevante Releases gibt, die nur angemeldete Konten sehen. Der Client SOLL abgemeldeten Nutzern mit installierten Inhalten dieses Servers einen Hinweis zeigen. Das Feld DARF nichts über einzelne Inhalte verraten.

Statische Server ohne täglichen Signierlauf SOLLEN für `timestamp` 7 bis 30 Tage Gültigkeit wählen. Neue Releases erreichen Clients dann entsprechend später, Sperrungen ebenfalls.

### Gesicherte Zeit

Abläufe prüft der Client nicht blind gegen die Rechneruhr.

1. Er speichert pro Server dauerhaft die höchste gesehene, signierte `server_time` und die höchste je gesehene Rechnerzeit.
2. Als „jetzt“ gilt der größte dieser drei Werte: Rechneruhr, höchste Serverzeit, höchste je gesehene Rechnerzeit.
3. Liegt die Rechneruhr mehr als 5 Minuten hinter der höchsten je gesehenen Zeit, MUSS der Client das als Zurückstellen werten: Jedes `offline_until` gilt dann als abgelaufen, bis er wieder online geprüft hat.
4. Weicht die Rechneruhr mehr als 5 Minuten von der Serverzeit ab, zeigt der Client einen Hinweis zur Systemuhr. Liegt die server\_time eines frisch geladenen, gültigen Timestamps unter dem gespeicherten Höchstwert der Rechnerzeit, setzt der Client diesen Höchstwert für den Server darauf zurück. So sperrt eine einmal falsch gestellte Uhr nicht dauerhaft.

## A5 Anmeldung und Sitzung

Jeder Server nennt seine eigenen Methoden. Der Client überträgt nie Anmeldungen von einem Server auf einen anderen. Geprüft wird immer vom Server, der Client reicht nur Token weiter.

**Wer Token ausstellt:** Jeder FSIP-Server mit Profil `auth` hat einen eigenen Authorization Server (`auth.issuer`). Nur dieser stellt Token für den FSIP-Server aus. Das kann eine fertige Software sein (z. B. Keycloak). Externe Anbieter wie Apple, Google, Microsoft Entra oder der Uni-Login sind dem Authorization Server vorgeschaltet: Er leitet die Anmeldung dorthin weiter und stellt danach sein eigenes Token aus. So bekommen alle Token die richtige Zielangabe und Bindung, egal welcher Anbieter dahinter steht.

| Methode | Ablauf | Standard |
| --- | --- | --- |
| `none` | Keine Anmeldung | – |
| `oidc` | System-Browser öffnet die Anmeldeseite des Authorization Servers. Dort sind Passwort, Passkey, Apple, Google oder Uni-Login möglich, je nach Server. Rückkehr über eine Loopback-Adresse | OAuth 2.0 Authorization Code (RFC 6749) mit PKCE (RFC 7636), Apps nach RFC 8252 |
| `os_sso` | Der Client holt beim Betriebssystem ein Token des Firmen-Identity-Providers (Windows WAM, macOS Platform SSO) und tauscht es am Authorization Server ein. Im Firmennetz ohne Cloud: Kerberos an `{as}/negotiate/token` | Token Exchange (RFC 8693), SPNEGO (RFC 4559) |
| `mtls` | Zertifikat aus dem OS-Speicher oder von der Smartcard, die PIN fragt das Betriebssystem. Der Client holt damit direkt ein Token am Token-Endpunkt | RFC 8705 |
| `device_code` | Code am Gerät, Freigabe am Handy | RFC 8628 |
| `api_key` | Fester Schlüssel im Header, nur für Maschinen | – |

Passkeys sind keine eigene Methode. Ein nativer Client kann Passkeys für beliebige fremde Server nicht selbst abfragen, deshalb laufen sie auf der Anmeldeseite im System-Browser.

**Client-Registrierung:** Alle FSIP-Clients sind öffentliche Clients mit der festen `client_id` `urn:fsip:client`. Der Authorization Server MUSS sie mit Redirect auf `http://127.0.0.1:{port}/callback` und `http://[::1]:{port}/callback` bei beliebigem Port annehmen (RFC 8252, Abschnitt 7.3). Eigene Link-Schemata wie `fsip://` DARF der Client für Rücksprünge nicht verwenden, weil andere Programme sie abfangen könnten.

Viele Identity-Produkte vergeben Client-IDs selbst. Der Server KANN deshalb im Manifest `auth.client_id` angeben, der Client nutzt dann diesen Wert. Außerdem nennt das Manifest `auth.resource` (der genaue Wert für den Parameter `resource`) und `auth.scope` (Standard `openid fsip`). Ist Kerberos möglich, steht die Adresse unter `auth.negotiate_endpoint`.

**Smartcard und Gerätezertifikat:** Bei `mtls` nutzt der Client `grant_type=client_credentials` am Token-Endpunkt (RFC 8705). Das Subjekt des Zertifikats wird zu `sub`. Die Endpunkte unter `{me}` MÜSSEN dann ebenfalls mTLS sprechen, damit die Bindung prüfbar ist. Verlangt ein Server zusätzlich zur Anmeldung der Person ein verwaltetes Gerät, steht im Manifest `auth.device_binding: "mtls"`: Der Client baut die Verbindung dann mit dem Gerätezertifikat auf, die Person meldet sich darüber mit ihrer Methode an. Pflicht-Updates im Hintergrund nutzen nur das Gerätezertifikat und brauchen keine gesteckte Smartcard.

**Regeln für Token**

1. Bei `oidc` MUSS der Client den System-Browser nutzen. Eingebettete Browserfenster DARF er für die Anmeldung nicht verwenden.
2. Der Client MUSS die Basisadresse des FSIP-Servers als `resource` angeben (RFC 8707). Der FSIP-Server MUSS Token ablehnen, deren Zielangabe (`aud`) nicht ihn nennt.
3. Der Client MUSS Token per DPoP (RFC 9449) an einen Schlüssel binden, der nur für diesen einen Server gilt. Bei `mtls` bindet stattdessen das Zertifikat. Die Bindung steht im Token als `cnf.jkt` (Fingerabdruck nach RFC 7638) beziehungsweise `cnf.x5t#S256`.
4. Alle Token-Antworten folgen RFC 6749 Abschnitt 5.1 (`access_token`, `token_type`, `expires_in`, `refresh_token`).
5. Access-Token SOLLEN höchstens 15 Minuten gelten. Refresh-Token SOLLEN bei jeder Erneuerung wechseln.
6. Braucht eine Aktion eine stärkere Anmeldung, antwortet der Server mit `401`, dem Header `WWW-Authenticate` mit `error="insufficient_user_authentication"` und `acr_values` oder `max_age` (RFC 9470) sowie dem Fehler im Format aus A9. Der Client startet die Anmeldung mit diesen Werten neu.
7. Abmelden: Der Client widerruft das Refresh-Token am Authorization Server (RFC 7009) und löscht danach Token, DPoP-Schlüssel, Inhaltsschlüssel und alle für dieses Konto gespeicherten Daten dieses Servers (C2). Installierte Inhalte gehören nicht dazu und bleiben nutzbar.
8. *(Änderung 2027-01-E)* Der Client DARF eine Anmeldung nur starten, wenn Root-Kette, Server-Manifest und ein nicht abgelaufener Timestamp geprüft sind. Auf der Anmeldeaufforderung MUSS er die Domain des Servers, den Stand der Bestätigung der Server-ID und den Host von `auth.issuer` zeigen.
9. *(Änderung 2027-01-E)* Eine Sitzung gilt je Server und ist unabhängig davon, welchen Server die Oberfläche zeigt. Der Client DARF sie ohne geöffneten Store verwenden, aber nur für Aufgaben zu installierten Inhalten dieses Servers: Bereich abgleichen, Entitlement-Kopf erneuern, Schlüssel und Zugriffszeichen holen, Spielstände abgleichen.
10. *(Änderung 2027-01-E)* Eine Anmeldung, die den Nutzer einbezieht (System-Browser, Gerätecode, PIN-Abfrage einer Smartcard), DARF der Client nur nach einer Handlung des Nutzers starten, nie aus einem Hintergrundvorgang.
11. *(Änderung 2027-01-E)* Token DARF der Client nur an `{me}`, an `{realms}` im Modus `token` und an den Authorization Server senden, nie an `{pub}` oder `{chunks}`.

**Sitzungsinformation:** `GET {me}/session`

```json
{"sub": "a8f3…", "display_name": "Anna Beispiel",
 "groups": ["studierende", "fb-informatik"],
 "auth_time": "2026-12-11T08:02:00Z", "acr": "urn:fsip:acr:mfa",
 "session_expires": "2027-01-10T08:02:00Z"}
```

`sub` SOLL pro Server pseudonym sein, damit Server Nutzer nicht untereinander verknüpfen können. Kontoverwaltung (Registrieren, Passwort, Studentenstatus) ist Sache des Servers und nicht Teil von FSIP. Bietet der Server Registrierung an, setzt er im Manifest auth.registration auf true. Der Client zeigt dann neben „Anmelden“ auch „Konto erstellen“ und startet dafür dieselbe Anmeldung im System-Browser mit dem Parameter prompt=create (OpenID Connect Initiating User Registration). Formulare für Konten zeigt der Client nie selbst an. Außerdem verlinkt der Client nur auf `server.account_url` aus dem Manifest.

## A6 Katalog und Layout

### Snapshot

Der Snapshot ist das signierte Inhaltsverzeichnis eines Servers: Für jede aktuelle `targets`-Datei (Katalog-Teile, Produktseiten, Release-Listen, Layout, Übersetzungen, Suchdaten) nennt er Hash und Version. Damit er auch bei Hunderttausenden Einträgen klein bleibt, ist er ein Baum (Merkle-Baum).

**Aufbau**

- Jeder logische Name (z. B. `items/de.firma.tool`) wird über SHA-256 seines Namens einem Fach zugeordnet. `fanout` gibt an, wie viele Ebenen und Fächer es gibt, z. B. `[64, 64]` = zwei Ebenen mit je 64 Fächern, also 4.096 Blätter.
- Nur die Wurzel ist signiert (Rolle `snapshot`). Alle Knoten darunter sind über ihren Hash an die Wurzel gebunden und brauchen keine eigene Signatur.
- Kleine Server setzen `fanout: []`. Dann enthält die Wurzel die Dateiliste direkt, und der ganze Snapshot ist eine einzige Datei.

```json
// {pub}/snapshot/{hash}.json  (Wurzel, signiert)
{"version": 8812, "expires": "2026-12-18T00:00:00Z",
 "fanout": [64, 64], "nodes": ["sha256:…", …],
 "prev": {"version": 8811, "delta": "sha256:…"}}

// {pub}/snapshot-node/{hash}.json  (Zwischenknoten oder Blatt)
{"nodes": ["sha256:…", …]}
{"files": {"items/de.firma.tool": {"hash": "sha256:…", "version": 87}}}

// {pub}/snapshot-delta/{hash}.json  (Änderungen zwischen zwei Versionen)
{"from": 8811, "to": 8812,
 "files": {"releases/de.firma.tool": {"hash": "sha256:…", "version": 88},
           "items/de.alt.tool": null}}
```

**Abgleich durch den Client**

1. Neue Wurzel laden und prüfen.
2. Ist `prev.version` die gespeicherte Version, lädt er die Delta-Datei. Ihr Hash steht in der signierten Wurzel, sie ist also gesichert. So kann er sich über eine Kette von bis zu 32 Deltas nach vorne hangeln.
3. Liegt der letzte Stand weiter zurück, steigt er im Baum nur zu den Fächern ab, deren Hash sich geändert hat, oder prüft gezielt die Pfade der Inhalte, die er installiert hat.

**Größenordnung** (Schätzung für 250.000 Einträge mit 500 Änderungen pro Stunde): Wurzel etwa 2,5 KB, Blatt etwa 5 KB, Delta für 125 Änderungen etwa 6 KB. Ein Abgleich im Normalbetrieb kostet drei Anfragen und etwa 9 KB. Eine flache Liste wäre bei dieser Größe etwa 19 MB komprimiert und bei jeder Änderung neu zu laden.

**Regeln**

- Ein Snapshot-Knoten DARF höchstens 1 MiB groß sein. Der Server wählt `fanout` so, dass das eingehalten wird.
- Die Ergebnisse von changes sind nicht signiert. Der Client MUSS sie gegen die nächste signierte Wurzel prüfen, bevor er sie dauerhaft übernimmt.
- `targets`-Dateien tragen kein eigenes Ablaufdatum. Ihre Aktualität ergibt sich aus Snapshot und Timestamp. So muss ein Server nicht alle Dateien regelmäßig neu signieren.

**Konsistenz und veraltete Stände**

- Jeder Eintrag, auf den Katalog, Layout oder eine Produktseite verweisen, MUSS im selben Snapshot stehen. Ein Server DARF keinen Snapshot veröffentlichen, der auf fehlende Dateien zeigt. Das Werkzeug `fsip-pack` und der Referenz-Server prüfen das vor dem Veröffentlichen.
- Inhaltsadressierte Dateien eines älteren Snapshots MÜSSEN mindestens so lange abrufbar bleiben, wie dieser Snapshot gültig ist (`expires`). Ein Client mit leicht veraltetem Stand bekommt so nie einen toten Link.
- Bekommt der Client trotzdem `404`, lädt er Timestamp und Snapshot neu und versucht es einmal mit dem neuen Hash.
- Ist ein Eintrag im neuen Snapshot entfernt (`null` in der Delta-Datei oder nicht mehr im Blatt), zeigt der Client „Nicht mehr verfügbar“. Installierte Inhalte bleiben installiert und nutzbar, sofern die Berechtigung es zulässt. Updates gibt es dafür keine mehr.

### Bereich für Angemeldete (`realms@1`) *(Änderung 2027-01-E)*

1. In dieser Fassung gibt es genau einen Bereich mit der ID `members`. Ihn sieht jedes Konto mit gültigem Token. Andere Bereichs-IDs sind reserviert (spätere Fassung `realms@2`). Ein Client MUSS sie ignorieren.
2. Unter `{realms}/members/` gelten dieselben festen Pfade wie unter `{pub}`: `snapshot/`, `snapshot-node/`, `snapshot-delta/`, `catalog/`, `items/`, `releases/`, `manifests/`, `assets/`, `layout/`, `strings/`, `search-index/`, *(Änderung 2027-01-H)* `look/`. `root/` und `timestamp.json` gibt es dort nicht.
3. Die Wurzel des Bereichs-Snapshots ist mit der Rolle `snapshot` signiert und MUSS `"realm": "members"` tragen. Der öffentliche Snapshot DARF `realm` nicht tragen. Der Client MUSS eine Wurzel mit unpassendem `realm` ablehnen.
4. Alle Dateien des Bereichs sind wie in A4 Schritt 4 geprüft. Keine andere Rolle als `targets` (bei Delegation zusätzlich der Herausgeber) DARF Kataloge, Produktseiten, Release-Listen oder Manifeste beglaubigen.
5. `items/<id>` und `releases/<id>` eines Inhalts stehen entweder im öffentlichen Baum oder im Bereich, nie in beidem. `seq` gilt serverweit je Inhalt und Kanal.
6. Der öffentliche Baum DARF keinen Namen, keine ID, keinen Text und kein Bild eines Inhalts enthalten, der nur im Bereich steht. Einzige Ausnahme ist ein Teaser.
7. **Teaser:** Ein Katalogeintrag im öffentlichen Baum KANN `details: "login"` tragen (Standard `public`). Er enthält nur `id`, `kind`, `name`, `summary`, `icon`, `access` und nach Wahl `rating_age`. Im öffentlichen Baum gibt es für ihn weder `items/<id>` noch `releases/<id>`.
8. Worauf Katalog, Layout oder Produktseite des Bereichs verweisen, MUSS im Bereich oder im öffentlichen Baum stehen. `runtime.ref` DARF nur auf Inhalte in einem öffentlichen Baum zeigen.
9. Inhalte, deren Existenz auch vor angemeldeten Konten verborgen sein soll, gehören auf einen eigenen Server mit eigener Server-ID (Teil D). Gruppen-Bereiche mit Bereichskopf sind für eine spätere Fassung reserviert; `{me}/realms` ist reserviert.

**Teaser im Client:** Nicht angemeldet → Karte und „Anmelden, um Details zu sehen“. Angemeldet → volle Produktseite aus dem Bereich. Angemeldet, Profil `entitlements`, kein Recht `download` oder `view` → volle Produktseite, Aktion ersetzt durch „Für dein Konto nicht freigegeben“.

**Installiertes aus dem Bereich:** Abgemeldet oder Anmeldung abgelaufen → bleibt installiert und nutzbar, „Updates pausiert – anmelden“, bei `advisory` zusätzlich der Sicherheitshinweis. Konto gesperrt oder Zugang verloren → wie abgemeldet; Bereichsdaten, Schlüssel und angefangene Downloads werden gelöscht. Recht am Inhalt beendet → A8 „Ende eines Rechts“. `offline_until` vorbei → keine Wirkung auf Installiertes; Katalogdaten des Bereichs zeigt der Client erst nach neuer Prüfung.

### Katalogeintrag (kurz) und Produktseite (vollständig)

| Feld | Katalog | Produktseite | Pflicht |
| --- | --- | --- | --- |
| `id`, `kind`, `name`, `summary`, `icon` | Ja | Ja | MUSS |
| `categories`, `tags`, `facets` | Ja | Ja | KANN |
| `updated`, `released`, `price_hint`, `rating_age` | Ja | Ja | KANN |
| `access`: `free`, `login`, `entitlement`, `purchase` | Ja | Ja | MUSS |
| `markets` (Länder, in denen der Inhalt sichtbar und erhältlich ist) *(Änderung 2027-01-F)* | Ja | Ja | KANN |
| `publisher`, `developer` | – | Ja | MUSS |
| `description` (Blöcke) | – | Ja | MUSS |
| `media` (Bilder, Videos mit Alt-Text) | – | Ja | KANN, Alt-Text MUSS bei Bildern. *(Änderung 2027-01-H)* KANN je Eintrag eine Rolle tragen: `icon`, `capsule`, `cover`, `key_art`, `logo`, `backdrop` |
| `platforms`, `requirements` | Nur platforms (unterstützte os/arch-Paare), damit Filter ohne Produktseite funktionieren | Ja | MUSS für `app` und `package` |
| `relations`: `requires`, `extends`, `conflicts`, *(2027-01-J1)* `addons`, `companion_of`, `related` | `extends`, `companion_of` *(2027-01-J1)* | Ja | KANN |
| `contains` (nur Art `collection`) *(2027-01-J1)* | – | Ja | KANN |
| `age_rating` (USK, PEGI, ESRB, IARC) | – | Ja | Siehe A10 |
| `legal` (abweichender Verkäufer, Lizenz) | – | Ja | KANN |
| `attestations` (Nachweise) | – | Ja | KANN, siehe A11 |
| `page_blocks` (eigene Abschnitte, A6 „Gestaltete Seiten“) *(Änderung 2027-01-K1)* | – | Ja | KANN |

*(Änderung 2027-01-F)* **Märkte (`markets`):** Liste von Ländercodes (ISO 3166-1 Alpha-2, Großbuchstaben) und Gruppen (`EU` = alle Mitgliedstaaten der EU, `*` = überall), in denen der Inhalt sichtbar und erhältlich ist. Fehlt das Feld, gilt `*`. Katalogeintrag und Produktseite MÜSSEN denselben Wert tragen. Der Client bestimmt das Land des Nutzers aus seinen Einstellungen (Standard: Region der Systemsprache) und DARF es nicht über die IP-Adresse ermitteln. Steht das Land nicht in `markets`, blendet er den Inhalt in Listen, Suche und Layout-Quellen aus und zeigt auf der Produktseite (z. B. über einen Link) „In deinem Land nicht verfügbar“ ohne Installations- und Kaufknöpfe. Installiertes bleibt nutzbar und erhält weiter Updates. `markets` ist eine Angabe des Anbieters, keine Zugriffssperre: Wer Abrufe wirklich beschränken muss, setzt das am Server über Rechte durch (A8).

*(Änderung 2027-01-I)* **Sperrliste, Markt-Regeln und Demos.**

1. `markets_exclude` (Ländercodes) KANN am Inhalt, am Angebot (A8) und im Block `legal` (A10) stehen und geht `markets` vor. Sichtbar und erhältlich ist ein Inhalt, wenn das Land in `markets` steht und in keinem `markets_exclude`.
2. Das Server-Manifest KANN den Block `markets` tragen: `{"rules": [{"regions": ["JP"], "allow": {"price": "free", "kinds": ["document", "demo"], "editions": ["demo"]}, "sell": false, "include_items": […], "exclude_items": […]}], "unlocked": ["RU"]}`. Es gilt die Regel mit dem genauen Land, sonst die mit der Gruppe `EU`, sonst die mit `*`. Erlaubt ist ein Inhalt, wenn er alle gesetzten Bedingungen von `allow` erfüllt (`price: "free"` = Zugang `free` oder Preis 0; `kinds` = Inhaltsarten, der Wert `demo` steht für Demos jeder Art; `editions` = `full` oder `demo`) oder in `include_items` steht, und nicht in `exclude_items`. `sell: false` heißt „anzeigen, nicht verkaufen“; Kostenloses bleibt erhältlich.
3. Der Client wertet Sperrliste und Regeln aus: „nicht verfügbar“ blendet er wie bei `markets` aus und zeigt auf der Produktseite „In deinem Land nicht verfügbar“; bei „nur Anzeige“ zeigt er den Inhalt ohne Kaufknopf. Durchsetzen MUSS der Server (A8 Nr. 2).
4. **Demos:** Katalogeintrag und Produktseite KÖNNEN `edition` tragen (`full`, Standard, oder `demo`) und bei Demos `demo_of` mit der Kennung des Vollprodukts. Eine Demo ist ein eigener Inhalt mit eigenen Releases; `entitlements` (`source: "trial"`) bleibt für befristete Vollversionen.
5. **Hochrisiko- und Embargoländer** (RU, BY, CU, IR, KP, SY) gelten am Server als ausgeschlossen, solange sie nicht in `markets.unlocked` stehen; `markets: ["*"]` schließt sie nicht ein. Studio und CLI schalten sie nur nach einer Bestätigung mit Namen frei und vermerken sie im Prüfprotokoll (A14). Der Client hat dabei keine zusätzliche Pflicht.
6. Die Regel „keine IP-Ortung“ bindet nur den Client. Der Server ist für den Ort des Kunden verantwortlich und DARF eigene Belege nutzen (Rechnungsanschrift, Land des Zahlungsmittels, IP-Adresse).

*(Änderung 2027-01-J1)* **Beziehungen.** Wann was: Gehört etwas zum selben Produkt, wird mit ihm gebaut und veröffentlicht und darf jeder mit dem Recht am Produkt haben, ist es eine **Komponente** (A7). Braucht es die Basis und hat ein eigenes Recht, einen eigenen Preis, Release-Takt oder Herausgeber, ist es ein **Add-on** (`extends`). Ist es ohne die Basis nutzbar, ist es ein **Extra** (`companion_of`). Mehrere Inhalte zusammen sind ein **Bundle** (`collection` mit `contains`; Rechte entstehen je Inhalt). Eine Demo ist ein eigener Inhalt (`edition`, `demo_of`). `related` ist ein Hinweis ohne Wirkung.

1. `extends` (Liste mit höchstens einem Inhalt): Dieser Inhalt erweitert die genannte Basis und wird in deren Ordner installiert (A7). In Listen und in der Suche zeigt der Client ihn nur, wenn die Quelle ihn ausdrücklich nennt (`ids`); sonst erscheint er auf der Produktseite der Basis.
2. `addons` (an der Basis, höchstens 500, geordnet): die Add-ons, die die Basis anerkennt. Jeder genannte Inhalt MUSS `extends` auf diese Basis tragen. Ein Add-on erweitert kein Add-on.
3. `companion_of` (höchstens 8): Der Inhalt ist ein Extra zu den genannten Inhalten und allein nutzbar. Er wird in einen eigenen Ordner installiert.
4. `related` (höchstens 12): Hinweise ohne technische Wirkung.
5. Ein Inhalt der Art `collection` KANN `contains` (höchstens 200 Inhalts-IDs) tragen. Rechte entstehen immer je Inhalt.
6. Alle genannten Inhalte MÜSSEN im selben Baum stehen. Unbekannte IDs übergeht der Client. Katalogeintrag und Produktseite tragen `extends` und `companion_of` gleich.
7. Der Name `relations.service` ist für Hintergrunddienste reserviert.

**Inhaltsarten (`kind`):** `app`, `package`, `document`, `collection`, `feed`, `media`, `course`, `link`, `server-directory`. Unbekannte Arten zeigt der Client als „nicht unterstützt“ an.

**Beschreibungsblöcke:** `heading`, `paragraph`, `list`, `image`, `video`, `table`, `code`, `notice`, `link`. Text darin ist reiner Text mit einer kleinen Teilmenge an Auszeichnung (fett, kursiv, Link). Kein HTML.

**Sprachen:** Texte stehen entweder direkt als Sprachobjekt (`{"de": "…", "en": "…"}`) oder als Schlüssel `t:…` mit Übersetzungen in `strings/<sprache>`. Der Client wählt nach der Ersatzkette `de-AT → de → default`.

Katalog-Teile: Der Katalog besteht aus den `targets`-Dateien mit den logischen Namen `catalog/0` bis `catalog/<n>`. `catalog/0` ist der Katalog-Kopf und MUSS vorhanden sein. Nur er trägt `mode`, `parts` (Zahl der weiteren Teile), `categories`, `facets` und `sorts`. Die Teile ab `catalog/1` tragen nur `part`, `version` und `entries`. Kleine Server KÖNNEN alle Einträge direkt in `catalog/0` führen und `parts: 0` setzen.

```json
// catalog/0, der Katalog-Kopf
{"part": 0, "version": 3, "mode": "lazy", "parts": 12,
 "categories": [{"id": "lehre", "name": "t:cat.lehre"}],
 "facets": [{"id": "faculty", "name": "t:facet.faculty",
             "values": [{"value": "inf", "label": "t:faculty.inf"}]}],
 "sorts": ["title", "updated", "popularity"]}

// catalog/1 bis catalog/12
{"part": 1, "version": 7, "entries": [{"id": "de.firma.tool", "kind": "app", …}]}
```

`mode` ist `full` (Standard) oder `lazy` (siehe Suche). `sorts` nennt die Sortierungen, die der Client anbietet; fehlt das Feld, gelten alle fünf aus „Sortierung“ beim Layout.

### Layout

Das Layout ist optional. Ohne Layout zeigt der Client alle Einträge als Raster mit Suche. Mit Layout gilt:

- **Bausteine:** `hero`, `featured`, `row`, `grid`, `list`, `category_tiles`, `search`, `text`, `notice`, *(Änderung 2027-01-J)* `news` (`{"type": "news", "title", "feed": "<feed-id>", "limit": 1…10}`). Unbekannte überspringt der Client.
- *(Änderung 2027-01-J)* **Kacheln:** `tile.rating: true` erlaubt dem Client, auf Kacheln die Kurzform der Bewertung (A16) zu zeigen; er lädt die Zusammenfassungen dann gebündelt.
- **Quellen:** `ids` (feste Liste), `query` (Filter, Sortierung, Anzahl), `facet` (alle Werte eines Filters), `personal` (Liste aus `{me}/feeds`, nur mit Profil `feeds`).
- **Sortierung:** nur `title`, `updated`, `released`, `price`, `popularity`.
- **Gestaltung:** nur `accent` (der Client erzwingt Kontrast nach WCAG 2.2 AA), `logo`, `hero_image`. Sonst nichts.
  *(Änderung 2027-01-H)* Das gilt weiter für Clients und Server ohne `look@1`. Mit `look@1` (A15) bestimmt das Dokument `look/v1` das Aussehen; `accent` im Layout gilt nur, wenn der Look keine Akzentfarbe nennt. Bausteine des Layouts KÖNNEN zusätzlich `id`, `style` (Name eines Stils aus `styles` des Looks), `tile` (Name eines Kachel-Stils), `gap_before`, `visible` (Zeitfenster `from`/`until`) und in `columns` `span` tragen. Neue Bausteine mit `look@1`: `masthead`, `poster`, `media_text`, `banner`, `collection`, `mosaic`, `columns`, `marquee`, `divider`, `spacer`; Clients ohne `look@1` überspringen sie wie jeden unbekannten Baustein. Verweise in Bausteinen sind typisiert (`to`: `item`, `tab`, `collection`, `query` oder `url` nur mit `https` und Bestätigungsdialog); kein Verweis löst einen Kauf, eine Installation oder eine Anmeldung aus.
- **Tabs:** Das Layout gliedert sich in \`tabs\`, jeder mit \`id\`, Titel und Bausteinen. Wie viele der Client davon anzeigt, entscheidet er selbst.
- *(Änderung 2027-01-J1)* **Startansicht:** Das Layout KANN `start` tragen: `{"to": "item", "id": "<item-id>"}` oder `{"to": "tab", "id": "<tab-id>"}`. Bei `item` zeigt der Client beim Öffnen des Stores die Produktseite dieses Inhalts. Der Inhalt MUSS im selben Baum stehen. Ist er nicht vorhanden oder für den Nutzer nicht verfügbar (`markets`, Jugendschutzfilter), gilt das Layout ohne `start`. Clients, die `start` nicht kennen, zeigen das Layout. Ohne Layout: Enthält der Katalog genau einen Eintrag ohne `extends`, ohne `companion_of` und mit `edition` ungleich `demo`, SOLL der Client dessen Produktseite als Startansicht zeigen. Die Startansicht ändert nichts an Rahmen und Pflichtangaben (A15); gibt es von ihr aus nicht erreichbare Inhalte, bietet der Rahmen „Alle Inhalte“.

**Wiederholte Bausteine (`repeat`):** Damit ein Store mit vielen Kategorien das Layout nicht bei jeder neuen Kategorie ändern muss, kann ein Baustein eine Vorlage für jeden Wert eines Filters wiederholen:

```json
{"type": "repeat", "for_each": {"facet": "faculty"},
 "sort": "title", "max": 200,
 "template": {"type": "row", "title": "{value.name}",
              "source": {"kind": "query", "filter": {"facet": {"faculty": "{value.id}"}},
                         "limit": 12}}}
```

- Die Werte stehen nur einmal im Katalog unter den Filtern (`facets`). Kommt eine Fakultät dazu, erscheint ihre Reihe automatisch.
- Platzhalter gibt es nur zwei: `{value.id}` und `{value.name}` (der Name schon übersetzt). Weitere Logik ist bewusst nicht vorgesehen.
- `max` begrenzt die Wiederholungen, höchstens 500. Der Client baut die Reihen erst auf, wenn sie ins Bild scrollen.
- Texte im Layout SOLLEN als Schlüssel (`t:…`) stehen, mit Übersetzungen in `strings`. Eine neue Sprache ist dann nur eine neue Datei.

### Gestaltete Seiten *(Änderung 2027-01-K1)*

Diese Regeln legen das JSON der Layout-Erweiterungen aus „Gestaltung“ fest und führen eigene Abschnitte für Produktseiten ein. Alles bleibt Daten aus festen Listen: kein Markup, kein CSS, kein Code. Texte sind lokalisierte Texte (A6 „Sprachen“) und gelangen nur als Text ins Dokument; nur `paragraph` und `list` einer Produktseite und der Text von `media_text` dürfen die kleine Auszeichnung der Beschreibungsblöcke tragen.

1. **Gemeinsame Felder** jedes Bausteins (auch der bisherigen) und jedes Abschnitts: `id` (`^[a-z0-9][a-z0-9_-]{0,63}$`, im Dokument eindeutig), `style` (Name in `styles` des Looks), `tile` (Name in `tiles`, nur Bausteine mit Kacheln; nicht auf Produktseiten), `gap_before` (`none`, `s`, `m`, `l`, `xl`; Standard: Abstand des Clients), `visible` (`{"from", "until"}` in RFC 3339, mindestens eins; `from` einschließlich, `until` ausschließlich), `hidden` (`true`: Entwurf, nicht zeigen), `span` (1…12 von 12, nur in `columns`). Der Client wertet `visible` mit der gesicherten Zeit (A4) aus; Unbekanntes und ungültige Werte übergeht er (es gilt der Standard).
2. **Bildverweis** (`image`): `{"look": "<schlüssel>"}` (Asset der Art `image` im Look) oder `{"asset": "sha256:…"}` (Datei unter `{pub}/assets/`, wie Bilder der Beschreibung), genau eins von beiden, dazu `alt` (höchstens 300 Zeichen) oder `decorative: true`. Ohne Alt-Text und ohne `decorative` lässt der Client das Bild weg; ohne Look entfallen Bilder aus dem Look. Bilder lädt und prüft der Kern wie alle anderen.
3. **Verweis** (`link`, `links`): `{"to": "item"|"collection", "id": "<item-id>"}`, `{"to": "tab", "id": "<tab-id>"}`, `{"to": "query", "query": {"filter", "sort", "limit"}}` (wie Quellen, höchstens 48 Treffer, als Liste gezeigt), `{"to": "url", "url": "https://…"}` (nur `https`, mit Host, ohne Zugangsdaten, höchstens 2 048 Zeichen; der Client öffnet sie nach seinem Bestätigungsdialog im System-Browser), jeweils mit optionalem `label` (höchstens 40 Zeichen; Standard: Name des Ziels). Ziele, die es nicht gibt oder die der Nutzer nicht sehen darf (`markets`), fallen weg. Kein Verweis löst einen Kauf, eine Installation oder eine Anmeldung aus; Verweise sind nie gefüllte Pillen in Akzentfarbe (A15 Nr. 3).
4. **Neue Bausteine** (Grenzen in Zeichen: Titel 120, Text 600, Dachzeile `eyebrow` 40):

| `type` | Felder | Regeln |
| --- | --- | --- |
| `masthead` | `title` (Standard: Name des Stores), `eyebrow`, `text`, `image`, `links` (≤ 2), `align` (`start`, `center`) | Auf der Fläche `masthead` des Looks. Enthält ein Tab einen `masthead`, setzt der Client keinen eigenen Kopf davor |
| `poster` | `item` (MUSS), `eyebrow`, `title`, `text` (Standard: Name und Kurztext), `image` (Standard: Icon), `align` | Hauptknopf des Clients als Schutzelement; fehlt der Inhalt, entfällt der Baustein |
| `media_text` | `eyebrow`, `title`, `text`, `image`, `side` (`start`, `end`), `links` (≤ 2) | `title` oder `text` MUSS |
| `banner` | `title`, `text`, `image` (klein), `link`, `tone` (`neutral`, `accent`, `inverse`) | `title` oder `text` MUSS |
| `collection` | `title`, `text`, `image`, `source` (MUSS, `ids` oder `query`), `link` | Ohne sichtbare Inhalte entfällt der Baustein |
| `mosaic` | `title`, `cells` (2…7): je `item` oder `link` (genau eins), `title`, `text`, `image`, `size` (`s` = 1 × 1, `m` = 2 × 1, `l` = 2 × 2) | Felder ohne Ziel entfallen |
| `columns` | `title`, `blocks` (2…4) | Erlaubt: `text`, `notice`, `media_text`, `banner`, `poster`, `list`, `divider`, `spacer`; Summe von `span` ≤ 12, ohne `span` teilen sich die Spalten den Rest; nicht verschachtelt |
| `marquee` | `title` (nur für Hilfstechnik), `texts` (1…12, je ≤ 60) oder `source`, `speed` (`slow`, `normal`) | Läuft nur bei Bewegung `full`; hält mit „Bewegung pausieren“, nach 60 s ohne Eingabe, außerhalb des Bilds, beim Zeigen und mit Fokus an. Bei `reduced`/`off` steht es als umbrechende Zeile |
| `divider` | `label` (≤ 40) | Linie |
| `spacer` | `size` (`s`, `m`, `l`, `xl`) | Leerraum |

5. **Eigene Abschnitte der Produktseite** (`page_blocks`, höchstens 40, mit Inhalt von `columns` höchstens 80, höchstens 24 Bilder): `heading` (`text` ≤ 120, `level` 2 oder 3), `paragraph` (`text` ≤ 2 000), `list` (`items` 1…20, `ordered`), `quote` (`text` ≤ 600, `cite` ≤ 80), `image` (`image` MUSS, `caption`, `width`: `normal`, `wide`), `gallery` (`images` 2…12), `media_text`, `banner`, `columns` (2…4; erlaubt `heading`, `paragraph`, `list`, `quote`, `image`, `media_text`, `banner`, `divider`, `spacer`), `divider`, `spacer`. Gemeinsame Felder nach Nr. 1 außer `tile`. Der Client zeigt sie unter Kopf, Metadatenleiste und Bildergalerie und vor der Beschreibung. Kopf mit Titel, Hauptknopf mit Preis, Altersplakette und alle Pflichtangaben bleiben Elemente des Clients und an ihrem Platz (A15 `product`: sichtbar bei 900 × 560). Unbekannte Abschnitte überspringt der Client.
6. **Prüfung:** Werkzeuge (CLI, Studio, Server mit `admin@1`) prüfen vor der Veröffentlichung Schema, Grenzen, Kennungen, Ziele von Verweisen (Inhalte im selben Baum, Tabs im Layout), Bildschlüssel im Look und Alt-Texte; Fehler verhindern die Veröffentlichung. Bausteine eines Tabs höchstens 80 (mit Inhalt von `columns`). Der Client prüft nicht strenger als nötig: Er lässt Ungültiges weg, statt die Seite abzulehnen.

```json
{"type": "masthead", "eyebrow": "Winter update", "title": "Small games, made with care.",
 "image": {"look": "key_art", "alt": "Evening hills"}, "align": "start",
 "links": [{"to": "item", "id": "org.example.tetra"}, {"to": "tab", "id": "about", "label": "About us"}]}
{"type": "columns", "blocks": [{"type": "text", "title": "Fair", "text": "Pay once.", "span": 8},
                               {"type": "notice", "text": "Free updates.", "span": 4}]}
// Produktseite
{"page_blocks": [{"type": "heading", "text": "What's inside"},
                 {"type": "gallery", "images": [{"asset": "sha256:…", "alt": "Classic board"}, {"look": "shot", "alt": "Night theme"}]},
                 {"type": "banner", "title": "Soundtrack", "link": {"to": "item", "id": "org.example.ost"}, "style": "glow"}]}
```

### News (`kind: feed`) *(Änderung 2027-01-J)*

1. Zu einem Inhalt der Art `feed` gehören die `targets`-Dateien `news/<feed-id>/0` (Kopf, Typ `application/vnd.fsip.news+json`), nach Bedarf `news/<feed-id>/1` bis `/<n>` (Archiv) und je Beitrag `posts/<feed-id>/<post-id>` (Typ `application/vnd.fsip.post+json`). `<post-id>`: 1 bis 64 Zeichen aus `a–z`, `0–9`, `-`.
2. Kopf: `{"feed", "version", "part": 0, "parts": n, "posts": [Kurzform …]}` mit den neuesten höchstens 200 Beiträgen, neueste zuerst (angeheftete DÜRFEN vorn stehen); Archivteile tragen je höchstens 200 ältere.
3. Kurzform: `{"id", "type", "title", "summary", "published_at", "updated_at", "item", "release": {"item", "seq"}, "cover": {"asset", "alt"}, "pinned", "starts_at", "ends_at", "notify", "feedback"}`. Titel höchstens 120, `summary` höchstens 300 Zeichen. Beitrag: Kurzform plus `feed`, `blocks` (Beschreibungsblöcke nach A6) und `author` (Text). Ein Beitrag ist höchstens 256 KiB groß. Ein Bild ohne `alt` ist ungültig.
4. `type`: `news`, `devlog`, `patch_notes` (SOLL `release` tragen), `event` (MUSS `starts_at` tragen), `sale` (MUSS `ends_at` tragen). Unbekannte Werte zeigt der Client als `news`.
5. `notify`: `none`, `list` (Standard) oder `alert`. Bedeutung und Grenzen stehen in C6. `sale` gilt als Werbung.
6. Der Katalog-Kopf KANN `news` (ID des Feeds des Stores) nennen. Eine Produktseite KANN `news: {"feed": "<feed-id>"}` nennen; der Client zeigt dort die Beiträge, deren `item` dieser Inhalt ist, oder alle, wenn kein Beitrag des Feeds ein `item` trägt.
7. Titel und Texte von Beiträgen sind signierte Texte des Stores; der Client setzt sie immer als Text, nie als Auszeichnung. Feeds in `members` liegen in dessen Baum.

### Suche

- Mit Profil `search`: `GET {pub}/search?q=&filter=&sort=&cursor=&limit=` liefert IDs und einen `next_cursor`. Der Server löst dann auch `query`-Quellen des Layouts auf (`GET {pub}/search` mit denselben Parametern), sodass der Client nicht den ganzen Katalog laden muss. Alle Parameter sind optional. `q` ist freier Suchtext. `filter` ist der Filter (Form siehe unten) als kompaktes JSON in UTF-8, kodiert mit base64url ohne Auffüllung (RFC 4648, Abschnitt 5). `sort` ist einer der Werte aus „Sortierung“ beim Layout; `title` sortiert aufsteigend, alle anderen absteigend. `cursor` ist der `next_cursor` der vorigen Antwort, für den Client undurchsichtig. `limit` ist 1 bis 100, Standard 20. Fehlerhafte Parameter beantwortet der Server mit 400 `invalid_request`. Beispiel: `{"kind":"app","tag":"statistik"}` wird zu `filter=eyJraW5kIjoiYXBwIiwidGFnIjoic3RhdGlzdGlrIn0`.
- Der Katalog-Kopf (catalog/0) KANN `mode: "lazy"` setzen. Dann lädt der Client nur die Katalog-Teile, die er für Anzeige und installierte Inhalte braucht, statt alle. Ohne Angabe gilt full: Der Client lädt alle Teile. Server mit mehr als etwa 20.000 Einträgen SOLLEN `lazy` nutzen und `search` anbieten.
- Ohne `search`: Der Server SOLL `search-index` bereitstellen, eine Liste aus `id`, `title`, `tags` und `text` je Eintrag. Der Client baut daraus selbst einen Index.
- Filter in `query` und `search` folgen einer festen Form: `{"tag": "…"}`, `{"kind": "…"}`, `{"category": "…"}`, `{"facet": {"<name>": "<wert>"}}`. Ein Filter ist ein solches Objekt oder eine Liste davon. Mehrere Schlüssel in einem Objekt und mehrere Objekte in einer Liste gelten als UND. Andere Schlüssel lehnt der Server mit 400 invalid\_request ab.
- Die Suche über alle Server gleichzeitig ist eine Funktion des Clients. Sie SOLL nur lokale Indizes nutzen oder vorher zustimmen lassen, weil Server sonst jede Suchanfrage sehen.

## A7 Releases, Datenstücke und Installation

### Release-Liste

Signiert mit `targets`.

```json
{"item": "de.firma.tool", "version": 87,
 "default_channel": "stable",
 "releases": [{
   "seq": 42, "version": "2.3.1", "channel": "stable",
   "released_at": "2026-12-10T09:00:00Z",
   "update_policy": {"type": "required_by", "deadline": "2026-12-24T00:00:00Z"},
   "rollout": {"percent": 100},
   "targets": [{"os": "windows", "arch": "x64", "min_os": "10.0.19045",
                "manifest": "sha256:…"}],
   "changelog": [{"category": "security", "blocks": […]}]}],
 "revoked": [39]}
```

- `seq` ist eine Ganzzahl, eindeutig je Inhalt und über alle Kanäle hinweg steigend. Der Client MUSS ein Release ablehnen, dessen `seq` kleiner ist als das höchste schon gesehene im selben Kanal. Ein gewolltes Zurückgehen ist ein neues Release mit höherem `seq`.
- `version` im Release ist nur für die Anzeige. `version` der Datei steigt mit jeder Änderung der Liste.
- Ziele (`targets`): `os` ist einer von `windows`, `macos`, `linux`, `android`, `ios`, `freebsd`, `any`, weitere mit `x-`. `arch` ist einer von `x64`, `x86`, `arm64`, `arm32`, `riscv64`, `universal`, `any`, weitere mit `x-` (etwa `x-6502`). Dazu KANN jedes Ziel angeben: `min_os` und `max_os` (Windows als Build-Nummer, z. B. 10.0.22000 für Windows 11; macOS als Versionsnummer, z. B. 13.0), `libc` für Linux (`glibc` mit Mindestversion oder `musl`), `requires_features` (z. B. `hyper-v`) statt Editionen wie Home oder Pro, `emulation_ok` (Intel-Build darf per Rosetta auf Apple Silicon laufen), `system_dependencies` (benötigte Systembibliotheken oder Pakete, die der Client vorab prüfen kann) und `permissions` (Netzwerk, Dateien außerhalb des eigenen Ordners, Kamera, Mikrofon, Hintergrunddienst). Ziele mit Architektur, die der Client nicht ausführen kann, bietet er nur zum Herunterladen an, nie zum Starten. Fehlt der Kanal, gilt `default_channel`.
- `update_policy.type`: `optional`, `recommended`, `required`, `required_by` (mit `deadline`), `security`. `required` und `security` gelten für alle Geräte im Kanal, auch außerhalb der Rollout-Gruppe. Der Client MUSS das Update dann vor dem nächsten Start anbieten und SOLL es mit einem Schritt ausführen („Aktualisieren und starten“). Einen Start der alten Fassung DARF er nur nach einer Warnung anbieten. Die Policy KANN dieses Angebot ausblenden. *(Änderung 2027-01-E: keine Startsperre)*
- `release_at` (optional) erlaubt Vorab-Download verschlüsselter Datenstücke. Den Schlüssel gibt der Server erst ab diesem Zeitpunkt heraus.
- `rollout.percent`: Hat der Server Entitlements, liefert er `rollout_seed` (A8). Sonst erzeugt der Client pro Server eine zufällige Geräte-ID, die er nie sendet. Gruppe = erste zwei Bytes von SHA-256(Seed oder Geräte-ID ‖ Item-ID ‖ seq) als Zahl modulo 100. Ein Release gilt für Gruppen kleiner als `percent`.
- `revoked` sperrt Releases. Der Client warnt bei installierten gesperrten Releases und aktualisiert.

### Release-Manifest

Signiert mit `targets`, bei Delegation zusätzlich mit dem Herausgeber-Schlüssel (A4).

**Datenstücke**

**Grenzen und Pfade**

```json
{"item": "de.firma.tool", "seq": 42,
 "target": {"os": "windows", "arch": "x64"},
 "size": 734003200,
 "parts": [{"hash": "sha256:…", "bucket": 0}, …],
 "launch": [{"id": "default", "label": {"de": "Starten"},
             "exec": "bin/tool.exe", "args": [], "workdir": ".",
             "env": {"DE_FIRMA_TOOL_MODE": "normal"}}],
 "save_paths": [{"base": "user_data", "path": "Firma/Tool"}],
 "install_steps": [{"type": "shortcut", "launch": "default"}],
 "chunking": "fastcdc"}

// Teil {pub}/manifests/{hash}.json, nur hash-gebunden
{"files": [
   {"type": "file", "path": "bin/tool.exe", "size": 5242880, "exec": true,
    "chunks": [{"hash": "sha256:…", "plain_hash": "sha256:…",
                "size": 4194304, "stored_size": 1834001,
                "encoding": "zstd+aes256gcm", "key_id": "k3"}]},
   {"type": "symlink", "path": "Tool.framework/Versions/Current", "target": "A"}]}
```

- Der Kopf ist signiert (`targets`, bei Delegation zusätzlich Herausgeber-Schlüssel). Die Teile sind nur über ihren Hash im Kopf gebunden und tragen weder `seq` noch Signatur.
- Jede Datei gehört in genau ein Fach: erstes Byte von SHA-256(Pfad), also bis zu 256 Teile. Ein Patch an wenigen Dateien ändert nur deren Teile, der Client lädt nur diese neu.
- Bei Delegation MUSS der Client prüfen, dass `item`, `seq` und `target` im Kopf genau dem Eintrag der Release-Liste entsprechen, der auf ihn verweist. So kann ein gehackter Server kein altes, vom Herausgeber signiertes Manifest unter neuer Nummer unterschieben.
- Die Position eines Datenstücks in der Datei ergibt sich aus der Reihenfolge und den Größen davor.

**Datenstücke**

- `hash` ist der SHA-256 der übertragenen Bytes. Der Client MUSS ihn prüfen, bevor er entpackt oder entschlüsselt. `plain_hash` prüft er danach.
- `encoding`: `identity`, `zstd` oder `zstd+aes256gcm`. Reihenfolge beim Erzeugen: erst komprimieren, dann verschlüsseln (AES-256-GCM, Nonce = erste 12 Bytes von `plain_hash`).
- **Geschützte Inhalte:** Für Einträge mit `access` ungleich `free` MÜSSEN alle Datenstücke verschlüsselt sein. Den Schlüssel gibt der Server nur über `GET {me}/keys/{item}` an Konten mit Berechtigung `download` heraus. Datenstücke dürfen so auf jedem CDN öffentlich liegen, ohne dass jemand an den Inhalt kommt.
- **Schlüssel-Epochen:** `key_id` benennt den Schlüssel. Unveränderte Datenstücke behalten bei einem Update ihre alte `key_id` und damit ihren Hash. Nur neue Datenstücke bekommen einen neuen Schlüssel. So funktionieren Delta-Updates auch bei verschlüsselten Inhalten.
- **Abruf zusätzlich begrenzen (optional):** Ein Server KANN `chunk_grant` anbieten. `POST {me}/chunk-grant` mit `item` und `seq` liefert `{"grant": "…", "expires_at": "…"}`, ein kurzlebiges Zugriffszeichen (10 bis 60 Minuten). Der Client hängt es als Query-Parameter `fsip_grant` an jede Chunk-Adresse an, z. B. `{chunks}/{hash}?fsip_grant=…`, und das CDN prüft es. Im Pfad DARF das Zeichen nie stehen. Der Client sendet es nur an Adressen aus `endpoints.chunks` und schreibt es nie in Protokolldateien. Läuft es ab, holt er ein neues. DPoP pro Datenstück ist am CDN nicht prüfbar und wird dafür nicht verwendet. Hinweis für Betreiber: Das CDN SOLL `fsip_grant` aus dem Cache-Schlüssel herausnehmen, sonst bekommt jeder Nutzer einen eigenen Cache-Eintrag.
- Der Client MUSS das Entpacken abbrechen, sobald mehr als `size` Bytes entstehen. Ein Datenstück DARF entpackt höchstens 16 MiB groß sein.
- Wie der Server zerlegt, ist seine Sache. `chunking` ist nur ein Hinweis.

**Grenzen und Pfade**

- Kopf und jeder Teil DARF höchstens 16 MiB groß sein.
- `endpoints.chunks` DARF eine Liste mehrerer Adressen sein. Der Client nimmt die erste erreichbare, weil jedes Stück über seinen Hash geprüft wird.
- Freien Speicher prüft der Client vor dem Download anhand von `size`.
- Pfade sind relativ, mit `/` getrennt. Der Client MUSS Pfade mit `..`, absolute Pfade und Laufwerksbuchstaben ablehnen.
- Symbolische Links nur als Eintrag vom Typ `symlink`, mit relativem Ziel innerhalb des Installationsordners.
- `save_paths.base` ist einer von `user_data`, `user_config`, `user_documents`.
- `launch.env` und `env_var` DÜRFEN nur Variablen mit dem Präfix der Item-ID setzen. Das Präfix ist die Item-ID in Großbuchstaben, in der `.` und `-` zu `_` werden, plus `_`: aus `de.firma.tool` wird `DE_FIRMA_TOOL_`, aus `de.my-studio.app` wird `DE_MY_STUDIO_APP_`.
- Kompatibilitätsschichten wie Proton wählt der Client, nie der Server.
- Ein Inhalt mit `relations.extends` wird in den Ordner seiner Basis-App installiert, unter `target_dir` relativ zu deren Installationsordner. *(Änderung 2027-01-J1)* Fehlt `target_dir`, gilt die Item-ID. Der Client MUSS die Installation vor dem ersten Datenstück ablehnen, wenn (a) die Basis nicht installiert ist, (b) die Basis den Inhalt nicht in `relations.addons` nennt und nicht beide über dieselbe Delegation signiert sind, oder (c) der Ordner des Add-ons (samt Staging und voriger Fassung) mit einem Pfad der Basis in irgendeiner ihrer Komponenten oder mit dem Ordner eines anderen installierten Add-ons zusammenfällt. Ein Add-on überschreibt nie Dateien der Basis. `launch` und Installationsschritte eines Add-ons DÜRFEN nur auf eigene Dateien zeigen. Eine neue Fassung der Basis, die in den Ordner eines installierten Add-ons schreiben würde, lehnt der Client ebenso ab. Wird die Basis deinstalliert, deinstalliert der Client ihre Add-ons mit; Extras bleiben. Übergang: Für (b) DARF ein Client in dieser Fassung statt abzulehnen warnen; Werkzeuge tragen `addons` beim Veröffentlichen selbst nach.

### Komponenten *(Änderung 2027-01-J1)*

Ein Release-Manifest KANN seine Dateien in wählbare Komponenten teilen (Sprachpakete, HD-Texturen, Server-Programm, Editor). Recht, Release und `seq` sind dieselben wie beim Inhalt.

```json
{"components": [
   {"id": "hd", "label": {"en": "HD textures"}, "default": false, "size": 4294967296, "download_size": 3006477107},
   {"id": "voice-common", "hidden": true},
   {"id": "voice-de", "group": "voice", "label": {"en": "German voices"}, "default": "language",
    "languages": ["de"], "requires": ["voice-common"]},
   {"id": "server", "label": {"en": "Dedicated server"}, "default": false}],
 "component_groups": [{"id": "voice", "label": {"en": "Voices"}, "select": "any"}],
 "launch": [{"id": "default", "label": {"en": "Play"}, "exec": "bin/snake.exe"},
            {"id": "server", "label": {"en": "Start server"}, "exec": "bin/snaked.exe", "components": ["server"]}],
 "install_steps": [{"type": "firewall_rule", "program": "bin/snaked.exe", "protocol": "udp",
                    "ports": [27015], "component": "server"}]}
// in einem Teil
{"type": "file", "path": "data/hd/atlas0.pak", "size": 536870912, "component": "hd", "chunks": […]}
```

1. `components` (KANN, höchstens 64): `id` (`^[a-z][a-z0-9_-]{0,31}$`, `base` ist reserviert), `label` (höchstens 60 Zeichen; Pflicht außer bei `hidden`), `default` (`true`, `false` oder `"language"`), `languages` (BCP 47; Pflicht bei `"language"`), `requires` (ohne Kreis, Tiefe höchstens 4), `group`, `hidden`, `size`, `download_size` (Anzeige vor dem Laden der Teile).
2. Jede Datei und jeder Link eines Teils KANN `component` tragen; ohne Angabe gehört sie zum Grundteil. Eine Datei gehört zu genau einer Komponente; ein Pfad kommt im Manifest genau einmal vor.
3. `component_groups`: `id`, `label`, `select`: `any` (Standard) oder `one` (genau eine; genau eine Komponente der Gruppe MUSS `default: true` tragen).
4. `launch[].components` und `install_steps[].component`: Der Eintrag gilt nur, wenn die genannten Komponenten installiert sind. `exec`, `program` und `driver` MÜSSEN im Grundteil oder in einer der genannten Komponenten liegen.
5. `size` im Kopf bleibt die Größe mit allen Komponenten.
6. Ein Client, der Komponenten unterstützt, MUSS den Grundteil immer installieren; `requires` auflösen und versteckte Komponenten nur darüber wählen; bei `"language"` vorwählen, wenn eine der Sprachen zu den Sprachen des Nutzers passt (Ersatzkette A13 Nr. 10); bei Updates nur gewählte Komponenten laden; Komponenten, die ein neues Release nicht mehr nennt, entfernen; neue Komponenten bei einem Update nicht von selbst hinzufügen; bei Reparatur nur gewählte Komponenten prüfen; beim Entfernen einer Komponente nur deren Pfade löschen und deren Installationsschritte zurücknehmen. Start-Einträge und Schritte einer nicht installierten Komponente führt er nicht aus; ein Installationshelfer plant mit derselben Auswahl.
7. Ein Client ohne Unterstützung installiert alle Dateien und führt alle Schritte aus. Ein Server DARF sich nicht darauf verlassen, dass eine Komponente fehlt.
8. Die Auswahl gilt je Installation und bleibt über Updates erhalten. Der Client DARF sie keinem Server mitteilen.

### Installationsvokabular

Installieren heißt immer zuerst: Dateien in einen Staging-Ordner, alles prüfen, dann atomar umschalten. Alles darüber hinaus geht nur über diese festen Schritte. Skripte gibt es nicht. Der Client merkt sich jeden ausgeführten Schritt und macht ihn beim Deinstallieren rückgängig.

| Schritt | Wirkung | Pflichtangaben und Grenzen | Rechte |
| --- | --- | --- | --- |
| `shortcut` | Verknüpfung im Startmenü oder Dock | `launch` (Start-ID). KANN: `label`, `desktop` (`true` = zusätzlich auf dem Schreibtisch) | Nutzer |
| `file_association` | Dateityp öffnet die App | `extension` (mit Punkt), `launch`. KANN: `mime_type`, `label`. Ausführbare und Systemtypen sind verboten (Sperrliste unten) | Nutzer |
| `url_handler` | Eigenes Link-Schema der App | `scheme` MUSS die Item-ID sein (z. B. `de.firma.tool`), `launch`. *(2027-01-J1)* `scheme` DARF NICHT `fsip` (auch nicht mit `fsip` beginnend), `http`, `https`, `file`, `mailto` oder ein anderes vom Betriebssystem belegtes Schema sein; der Client MUSS solche Schritte ablehnen. Werkzeuge vergeben solche Item-IDs nicht | Nutzer |
| `env_var` | Umgebungsvariable für den Nutzer | `name`, `value`. `name` nur mit Präfix der Item-ID; `PATH`, `LD_*`, `DYLD_*` sind verboten | Nutzer |
| `registry` | Windows-Registry-Eintrag | `hive` (`HKCU` oder `HKLM`; `HKLM` braucht Admin), `key` nur unter `Software\<Herausgeber>\<App>`, `value_type` (`string`, `expand_string`, `multi_string`, `dword`, `qword`), `value`. KANN: `name` (fehlt = Standardwert) | Nutzer oder Admin |
| `runtime` | Bekannte Laufzeit installieren (z. B. VC++) | `ref` mit `server`, `origin`, `item`, `min_seq` eines FSIP-Inhalts mit Herausgeber-Signatur (Format unten) | Admin |
| `firewall_rule` | Eingehende Verbindungen erlauben | `program` (Pfad im Installationsordner), `protocol` (`tcp` oder `udp`), `ports` (Zahlen oder Bereiche wie `"9000-9010"`). Nur eingehend und nur für dieses Programm | Admin |
| `service` | Hintergrunddienst einrichten | `program`, `start` (`auto`, `delayed`, `manual`). KANN: `args`, `label`. Läuft unter eigenem eingeschränktem Dienstkonto, nie als SYSTEM oder root; ein Feld `account` gibt es nicht | Admin |
| `kernel_driver` | Treiber, z. B. für Anti-Cheat | `driver` (signierte Treiberdatei im Installationsordner); Client zeigt immer eine Warnung | Admin |

Jeder Schritt ist ein Objekt mit `type` und den Feldern aus der Tabelle. `launch` verweist auf eine `id` aus `launch` des Manifests. Pfade folgen den Regeln oben. Bei `file_association` und `url_handler` übergibt der Client Datei oder Link als letztes Argument an diesen Start.

```json
"install_steps": [
  {"type": "shortcut", "launch": "default", "desktop": true},
  {"type": "file_association", "extension": ".fbericht", "launch": "default"},
  {"type": "url_handler", "scheme": "de.firma.tool", "launch": "default"},
  {"type": "env_var", "name": "DE_FIRMA_TOOL_HOME", "value": "%LOCALAPPDATA%\\Firma\\Tool"},
  {"type": "registry", "hive": "HKCU", "key": "Software\\Firma\\Tool",
   "name": "Mode", "value_type": "string", "value": "normal"},
  {"type": "runtime", "ref": {"server": "sha256:…", "origin": "https://runtimes.example",
                              "item": "com.microsoft.vcredist.2022", "min_seq": 14}},
  {"type": "firewall_rule", "program": "bin/server.exe", "protocol": "udp",
   "ports": [27015, "27020-27030"]},
  {"type": "service", "program": "bin/toolsvc.exe", "start": "delayed"},
  {"type": "kernel_driver", "driver": "drivers/anticheat.sys"}]
```

Sperrliste für `file_association`: Der Client MUSS diese Endungen ohne Rücksicht auf Groß- und Kleinschreibung ablehnen: `.exe` `.com` `.bat` `.cmd` `.ps1` `.psm1` `.vbs` `.vbe` `.js` `.jse` `.wsf` `.wsh` `.hta` `.msi` `.msp` `.msc` `.lnk` `.url` `.scr` `.pif` `.reg` `.inf` `.cpl` `.dll` `.sys` `.jar` `.appx` `.msix` `.appinstaller` `.application` `.sh` `.bash` `.zsh` `.run` `.command` `.app` `.pkg` `.dmg` `.so` `.dylib` `.desktop` `.appimage`. Zusätzlich MUSS er jede Endung ablehnen, die das Betriebssystem als ausführbar behandelt, etwa unter Windows alle Endungen aus `PATHEXT`.

Format von `runtime.ref`: `{"server": "<server-id>", "origin": "https://…", "item": "…", "min_seq": n}`. `server` ist die Server-ID (`sha256:…`), `origin` die HTTPS-Adresse, unter der der Client `/.well-known/fsip.json` dieses Servers lädt. Der Client installiert die Laufzeit nur, wenn dort genau diese Server-ID gilt, `origin` (nur der Host) in deren `origins` steht, das Release-Manifest per Delegation vom Herausgeber signiert ist und `seq` mindestens `min_seq` ist. Ist sie schon in passender Fassung installiert, überspringt er den Schritt. Der Server muss nicht in der Serverliste des Nutzers stehen; die Policy KANN fremde Laufzeit-Server verbieten.

Ein Client KANN Schritte nicht unterstützen oder per Policy verbieten. Dann MUSS er die Installation mit klarer Meldung ablehnen, statt sie halb auszuführen.

**Hinweis:** FSIP schützt keine installierte Anwendung. Der Client verhindert weder das Starten noch das Kopieren von Dateien, die er entschlüsselt und installiert hat. Rechte wirken bei der Auslieferung (A8 „Ende eines Rechts“). *(Änderung 2027-01-E)*

### Spiegel und Datenstücke *(Änderung 2027-01-E)*

- `endpoints.chunks` DARF eine Liste mehrerer Adressen (Spiegel) sein, in der Reihenfolge des Vorrangs. Jedes Datenstück ist über seinen Hash geprüft, deshalb sind Spiegel gleichwertig. Regeln für den Client:
  1. Er beginnt mit der ersten Adresse und bleibt bei einer Adresse, solange sie fehlerfrei antwortet.
  2. Bei Verbindungsfehler, Zeitüberschreitung, 5xx oder 429 ohne `Retry-After` wechselt er für dieses Datenstück zur nächsten Adresse.
  3. Liefert eine Adresse ein Datenstück mit falschem Hash, MUSS er das Stück verwerfen, von einer anderen Adresse laden und die fehlerhafte Adresse für diesen Server mindestens 60 Minuten meiden. Gibt es keine andere Adresse, wiederholt er genau einmal und bricht dann mit einem dauerhaften Fehler ab.
  4. Frühestens nach 10 Minuten DARF er eine gemiedene oder ausgefallene Adresse höheren Vorrangs wieder versuchen.
  5. Für jede Adresse gelten die Zonenregel (C2 Nr. 6) und `delivery.max_parallel`.
- Der Client SOLL die Schlüssel aller `key_id` eines Release-Manifests laden, bevor er das erste Datenstück lädt. So hängt ein laufender Download nicht an der Dauer der Sitzung.
- Geprüfte Datenstücke und daraus gebaute Dateien im Staging MUSS der Client über Unterbrechungen und Neustarts behalten und beim Fortsetzen wiederverwenden.

### Abruf geschützter Dateien (`realms@1`) *(Änderung 2027-01-E)*

1. Der Server MUSS jede Anfrage an `{realms}` prüfen, bevor er etwas über Bereich oder Datei preisgibt.
2. Modus `token`: Der Client sendet das Access-Token mit DPoP-Nachweis wie an `{me}`. Bei `mtls` MUSS `{realms}` mTLS sprechen.
3. Modus `grant`: `POST {me}/realm-grant` (ohne Rumpf) liefert `{"query": "fsip_grant=eyJ…", "expires_at": "…"}`. Der Client hängt `query` unverändert an jede Adresse unter `{realms}/members/` an. `query` ist für ihn undurchsichtig, höchstens 2.048 Zeichen lang und enthält nur Zeichen, die RFC 3986 in einer Query erlaubt. Er sendet es nur an Adressen aus `endpoints.realms` des geprüften Manifests, schreibt es nie in Protokolldateien und folgt damit keiner Weiterleitung auf einen anderen Host.
4. Ein Zeichen SOLL 5 bis 15 Minuten gelten und DARF höchstens 60 Minuten gelten. Es enthält keine Kontodaten.
5. Antworten unter `{realms}` MÜSSEN `Cache-Control: private` tragen, inhaltsadressierte zusätzlich `immutable`. Ein CDN des Betreibers DARF sie zwischenspeichern, wenn es die Prüfung vor jeder Auslieferung aus dem Cache wiederholt.
6. `POST {me}/chunk-grant` KANN statt `grant` ebenfalls `query` liefern. Ist `query` vorhanden, nutzt der Client es.
7. Für Inhalte, die nur im Bereich stehen, MÜSSEN die Datenstücke verschlüsselt sein oder `{chunks}` MUSS genauso geschützt sein wie `{realms}`.
8. Ein Client mit Profil `realms` MUSS beide Modi beherrschen.

### Offline-Paket

Ein `.fsipbundle` ist ein ZIP-Archiv ohne Kompression mit einer Datei `index.json` an der Wurzel. Es enthält alle Root-Fassungen ab `root/1.json`, das Server-Manifest, den Timestamp und die Snapshot-Wurzel vom Erstellzeitpunkt, die nötigen Snapshot-Knoten, Release-Listen, Release-Manifeste mit Teilen und alle Datenstücke.

- Prüfung: Root-Kette vollständig, Server-ID bestätigt, Snapshot und `targets`-Signaturen gültig, `seq` nicht kleiner als bekannt.
- Abgelaufene Timestamps und Snapshots im Paket werden akzeptiert, solange das Paket nicht älter ist als `bundle_max_age_days` aus der Policy (Standard 90 Tage). Bekannte gesperrte Releases bleiben gesperrt.
- Für geschützte Inhalte KANN das Paket eine Offline-Berechtigung enthalten: eine Entitlement-Liste mit Schlüsseln, gebunden an das Gerätezertifikat des Zielgeräts (`cnf.x5t#S256`).

## A8 Berechtigungen und Bestellungen

### Entitlements

`GET {me}/entitlements` liefert einen kleinen Kopf als DSSE-Hülle, signiert mit der Rolle `entitlements`. Die eigentliche Liste liegt daneben und wird nur geladen, wenn sie sich geändert hat.

```json
// Kopf, signiert
{"aud": "sha256:<server-id>", "sub": "a8f3…",
 "cnf": {"jkt": "…"},
 "revision": 4711,
 "expires": "2026-12-12T10:00:00Z", "offline_until": "2026-12-25T10:00:00Z",
 "items_hash": "sha256:…", "rollout_seed": "…"}

// {me}/entitlements/items/{hash}, nur hash-gebunden
{"items": [
   {"item": "de.firma.tool", "grant": ["download", "run"],
    "source": "org_role", "channels": ["stable", "beta"],
    "valid_until": null, "on_revoke": "lock"},
   {"item": "edu.uni.matlab", "grant": ["download", "run"],
    "source": "course", "valid_until": "2027-03-31T23:59:59Z",
    "seat": {"license_url": "flexlm://lic.uni.de:27000"}}]}
```

- `grant`: `view`, `download`, `stream` *(Änderung 2027-01-E: `run` entfällt, siehe unten)*. `source`: `free`, `purchase`, `subscription`, `org_role`, `course`, `trial`, `gift`, `redeem`, `family`.
- `aud` ist die Server-ID, `cnf` die Bindung an den Schlüssel des Geräts (`jkt` bei DPoP, `x5t#S256` bei `mtls`). Ein konformer Client MUSS Köpfe mit fremder `aud`, fremdem `sub` oder fremdem Schlüssel ablehnen. Bei `api_key` entfällt `cnf`.
- `revision` ist eine Ganzzahl, die der Server bei jeder Änderung erhöht. Der Client MUSS Köpfe mit kleinerer `revision` als der gespeicherten ablehnen. So lassen sich entzogene Rechte nicht durch eine alte Liste zurückholen.
- `expires`: Danach holt der Client einen neuen Kopf. `offline_until`: So lange gilt der letzte Stand ohne Netz, gemessen an der gesicherten Zeit aus A4. Fehlt der Wert, gilt `expires`.
- `on_revoke`: `keep` oder `remove` *(Änderung 2027-01-E: `lock` entfällt; Bedeutung siehe „Ende eines Rechts“)*.
- `seat` verweist auf externe Lizenzserver. Die Lizenzvergabe selbst ist nicht Teil von FSIP.
- `rollout_seed` dient der Rollout-Zuteilung (A7).

*(Änderung 2027-01-E)* **Neue Fassung von Beispiel und Feldliste** (ersetzt die beiden Blöcke oben; `run` und `lock` entfallen):

```json
// {me}/entitlements/items/{hash}, nur hash-gebunden
{"items": [
   {"item": "de.firma.tool", "state": "active", "grant": ["download"],
    "source": "org_role", "channels": ["stable", "beta"],
    "valid_until": null, "on_revoke": "remove"},
   {"item": "edu.uni.matlab", "state": "active", "grant": ["download"],
    "source": "course", "valid_until": "2027-03-31T23:59:59Z",
    "seat": {"license_url": "flexlm://lic.uni.de:27000"}},
   {"item": "de.indie.game", "state": "ended", "grant": [],
    "source": "purchase", "ended_reason": "refunded",
    "ended_at": "2026-12-10T14:03:00Z", "on_revoke": "keep"}]}
```

- `grant`: `view`, `download`, `stream`. Den Wert `run` gibt es nicht mehr. Ein Client MUSS ihn ignorieren, ein Server DARF ihn nicht mehr schreiben. FSIP kennt kein Recht zum Starten: Was installiert ist, startet das Betriebssystem auch ohne Client.
- `state`: `active` (Standard, wenn das Feld fehlt) oder `ended`. Ein Eintrag mit `ended` hat ein leeres `grant`.
- `ended_reason` (MUSS bei `ended`): `subscription_ended`, `refunded`, `chargeback`, `role_removed`, `course_ended`, `trial_ended`, `expired`, `revoked`. Weitere mit `x-`. `ended_at` (MUSS bei `ended`): Zeitpunkt.
- Der Server SOLL beendete Rechte mindestens 90 Tage als Eintrag mit `state: "ended"` führen. Fehlt ein früher vorhandener Eintrag ganz, behandelt der Client ihn wie `ended` ohne Grund und mit `on_revoke: "keep"`.
- `on_revoke`: `keep` (Standard) oder `remove`. Unbekannte Werte und den früheren Wert `lock` MUSS der Client wie `keep` behandeln.
- `valid_until`: Ende des Rechts, falls bekannt. Der Client SOLL das Ende ab 14 Tagen vorher anzeigen.
- `offline_until`: Bis dahin DARF der Client die zuletzt geprüfte Liste und lokal gespeicherte Inhaltsschlüssel ohne neue Abfrage verwenden, um zu installieren, zu aktualisieren oder zu reparieren. Danach DARF er gespeicherte Inhaltsschlüssel nicht mehr verwenden, bis er einen neuen Kopf geprüft hat. Auf das Starten oder Öffnen installierter Inhalte hat `offline_until` keine Wirkung. Fehlt der Wert, gilt `expires`.

### Ende eines Rechts *(Änderung 2027-01-E)*

1. Ein Recht gilt für den Client erst dann als beendet, wenn ein Kopf mit höherer `revision` und gültiger Signatur vorliegt, dessen Liste den Inhalt mit `state: "ended"` oder gar nicht mehr nennt. Ein abgelaufener Kopf, ein abgelaufenes `offline_until`, eine abgelaufene oder beendete Anmeldung und ein nicht erreichbarer Server sind kein Ende eines Rechts.
2. Ist `valid_until` nach der gesicherten Zeit überschritten, MUSS der Client neue Downloads für den Inhalt verweigern und SOLL „Zugriff abgelaufen“ anzeigen. Schritte nach Nr. 4 und Nr. 5 DARF er erst nach einer Bestätigung gemäß Nr. 1 ausführen.
3. Bei einem beendeten Recht MUSS der Client: laufende und wartende Downloads des Inhalts abbrechen und deren Staging löschen, die gespeicherten Inhaltsschlüssel des Inhalts löschen, keine Updates mehr laden und den Zustand mit Grund anzeigen.
4. Bei `on_revoke: "keep"` bleibt der Inhalt installiert. Der Client DARF das Starten oder Öffnen nicht verhindern.
5. Bei `on_revoke: "remove"` MUSS der Client den Nutzer einmal deutlich hinweisen und eine Deinstallation mit einem Schritt anbieten. Ohne Handlung des Nutzers DARF er nur deinstallieren, wenn die Policy des Geräts es erlaubt UND der Server per Policy als verwaltet eingetragen ist. Er MUSS dann warten, bis der Inhalt nicht läuft, vorher die Daten aus `save_paths` sichern und den Vorgang lokal protokollieren.
6. Der Server MUSS für beendete Rechte Schlüssel (`{me}/keys`), Zugriffszeichen und Streams verweigern (403 `entitlement_revoked`). Das ist die einzige Durchsetzung, auf die sich ein Anbieter verlassen kann. Wer die Nutzung bereits ausgelieferter Programme begrenzen will, tut das in der Anwendung selbst, zum Beispiel über `seat` oder einen eigenen Dienst.

### Inhaltsschlüssel

`GET {me}/keys/{item}` liefert die Schlüssel für verschlüsselte Datenstücke dieses Inhalts als DSSE-Hülle mit Rolle `entitlements`, gebunden an `aud`, `sub` und `cnf` wie oben: `{"item": "…", "keys": [{"key_id": "k3", "key": "…"}]}`. Nur Konten mit Berechtigung `download` bekommen sie, Schlüssel für `release_at` in der Zukunft erst ab diesem Zeitpunkt. Der Client MUSS Schlüssel im Schlüsselspeicher des Betriebssystems ablegen.

### Verkauf ohne eigenes Backend

Ein statischer Server ohne `entitlements` KANN Inhalte trotzdem verkaufen:

- Die Produktseite nennt `external_purchase_url`. Der Client öffnet sie im System-Browser. Dort kauft der Nutzer, zum Beispiel über einen Merchant of Record, und bekommt einen Lizenzschlüssel.
- Die Datenstücke sind verschlüsselt. Das Release-Manifest enthält unter `license_wrapped_keys` die Inhaltsschlüssel, jeweils verschlüsselt mit einem aus dem Lizenzschlüssel abgeleiteten Schlüssel (HKDF-SHA-256, Format unten).
- Der Client entschlüsselt so lokal, ohne Server-Anfrage. Ein geteilter Lizenzschlüssel funktioniert dabei überall. Das ist der bewusste Preis für den Verzicht auf ein Backend.

Ableitung und Format von `license_wrapped_keys`:

1. Lizenzschlüssel normalisieren: Leerzeichen und Bindestriche entfernen, Buchstaben a–z in Großbuchstaben wandeln. Das Ergebnis in UTF-8 ist das Eingangsmaterial.
2. Schlüssel ableiten: HKDF-SHA-256 (RFC 5869) mit `salt` = die 32 rohen Bytes der Server-ID, `info` = UTF-8 von `fsip license v1|<item>` (Item-ID des Manifests), Länge 32 Bytes.
3. Jeder Inhaltsschlüssel ist mit AES-256-GCM unter diesem Schlüssel verpackt. Die Nonce besteht aus 12 zufälligen Bytes, für jeden Eintrag neu. Zusatzdaten (AAD) sind die `key_id` in UTF-8. `wrapped` enthält Chiffrat und 16-Byte-Tag, zusammen 48 Bytes.

```json
"license_wrapped_keys": [
  {"key_id": "e1", "nonce": "<Base64, 12 Bytes>", "wrapped": "<Base64, 48 Bytes>"}]
```

Base64 ist hier das Standard-Alphabet mit Auffüllung. Schlägt die Prüfung des GCM-Tags fehl, ist der Lizenzschlüssel falsch. Der Client meldet dann nur „Lizenzschlüssel ungültig“.

### Bestellungen

Hintergründe stehen im Konzept, Abschnitt „Bezahlung im Client“. Hier die verbindlichen Teile.

1. `GET {pub}/offers/{id}`: Preis mit `price_type` (`gross` oder `net`), Währung, Steuerhinweis, Verkäufer (`seller` mit Name, Anschrift, Rolle `merchant` oder `reseller_of_record`), Rechtstexte als Blöcke. Angebote an Verbraucher MÜSSEN Bruttopreise nennen. *(Änderung 2027-01-I: ersetzt durch „Angebote an Verbraucher MÜSSEN den Preis in der Preisart nennen, die das Recht des Ziellandes verlangt“; ein aktiviertes Profil mit `tax.consumer_price: "gross"` verlangt `gross`, bei `net_plus_tax_at_checkout` (USA, Kanada) ist `net` zulässig und `summary` MUSS die Steuer vor der Bestätigung ausweisen. Neu: `markets_exclude`, `perpetual` (dauerhaft offline nutzbar, nicht entziehbar), `price.previous_lowest`, `price.personalised`.)* *(Änderung 2027-01-F)* Ein Angebot KANN `markets` tragen (Form wie A6); fehlt es, gelten die `markets` des Inhalts.
2. `POST {me}/orders` mit `Idempotency-Key` und dem Rumpf `{"lines": [{"offer": "<id>", "quantity": 1}], "country": "DE"}`. `lines` hat mindestens eine Position, `quantity` ist mindestens 1. `country` (KANN) ist das Land des Käufers für die Steuer; fehlt es, bestimmt der Server es selbst. *(Änderung 2027-01-F)* Ist ein Land bekannt (aus `country` oder der Rechnungsanschrift) und steht es nicht in `markets` des Angebots, MUSS der Server mit `403 region_blocked` antworten. Eine Ortung über die IP-Adresse ist dafür nicht vorgesehen. Antwort: `order_id`, `summary` (Aufbau unten), Pflicht-Zustimmungen (`consents`), Zahlwege (`payment_options`), `confirm_label`, `expires_at`, `summary_digest`.
3. `summary_digest` ist der SHA-256 von `summary`, kanonisiert nach JCS (RFC 8785). Der Client MUSS ihn selbst nachrechnen.
4. Der Client MUSS die Übersicht selbst anzeigen, mit allen Pflicht-Zustimmungen und einem Button mit dem Text zu `confirm_label`: `order_with_obligation_to_pay` („Zahlungspflichtig bestellen“), `subscribe_with_obligation_to_pay` („Kostenpflichtig abonnieren“), `get_free` („Kostenlos erhalten“), `request_approval` („Zur Freigabe senden“).
5. `POST {me}/orders/{id}/confirm` mit `Idempotency-Key` und dem Rumpf `{"payment_option": "<id>", "consents": ["<id>"], "summary_digest": "sha256:…", "return_to": "http://127.0.0.1:<port>/<pfad>"}`. `payment_option` ist eine `id` aus `payment_options`; bei `invoice` kommen `cost_center` und `po_number` dazu. `return_to` ist optional. Weicht der Digest ab, MUSS der Server mit `409 price_changed` antworten. Fehlt eine Pflicht-Zustimmung, antwortet er mit `400 invalid_request`.
6. Die Antwort enthält `action`: `hosted_url` (Zahlseite; den angezeigten Host MUSS der Client selbst aus der Adresse ableiten, nie aus einem Feld der Antwort), `none` (kostenlos oder Rechnung) oder `pending_approval`.
7. Der Client MUSS `hosted_url` im System-Browser öffnen und den Host anzeigen. Eingebettete Fenster DARF er dafür nicht nutzen. Die Zahlseite leitet am Ende auf eine Loopback-Adresse des Clients zurück, wenn der Client sie in `return_to` mitgeschickt hat. Die Rücksprung-Adresse DARF keine Geheimnisse tragen.
8. Freigeschaltet wird nur durch den Server, nachdem der Zahlungsdienstleister die Zahlung bestätigt hat. Der Client erfährt das über `GET {me}/orders/{id}` oder das Ereignis `order.changed`, nie über den Rücksprung allein. Ohne Live-Hinweise fragt der Client den Status mit wachsendem Abstand ab, von 2 bis 30 Sekunden.

Aufbau von `summary`:

```json
"summary": {
  "currency": "EUR", "price_type": "gross",
  "lines": [{"offer": "game-std", "item": "de.indie.game", "name": {"de": "Standard-Edition"},
             "quantity": 2, "unit_price": "19.99", "tax_rate": "19", "line_total": "39.98"}],
  "totals": {"net": "33.60", "tax": "6.38", "gross": "39.98"},
  "seller": {"name": "Indie Studio UG", "address": "Weg 2, 54321 Stadt, DE",
             "email": "shop@indie.de", "role": "merchant"}}
```

- Alle Beträge sind Dezimal-Strings mit Punkt, ohne Tausendertrennzeichen, mit so vielen Nachkommastellen, wie die Währung hat (EUR: 2). `tax_rate` ist der Steuersatz in Prozent, ebenfalls als Dezimal-String.
- `unit_price` und `line_total` stehen in der Preisart `price_type`; an Verbraucher ist das `gross`. `line_total` MUSS `unit_price` × `quantity` sein, `totals.gross` MUSS `totals.net` + `totals.tax` sein.
- Eine Bestellung hat genau eine Währung und genau einen Verkäufer.

**Zustände:** `created`, `pending_payment`, `processing`, `paid`, `fulfilled`, `failed`, `expired`, `canceled`, `refunded`, `disputed`, `pending_approval`.

**Zahlwege (`payment_options.type`):** `hosted_url`, `invoice` (mit `cost_center`, `po_number`), `free`. Weitere über Erweiterungen.

**Widerruf:** `POST {me}/orders/{id}/withdraw` mit `Idempotency-Key`. Der Server MUSS den Eingang sofort bestätigen.

*(Änderung 2027-01-I)* **Länderprofile im Bestellablauf**

1. `POST {me}/orders` nimmt neben `country` auch `region` (ISO 3166-2, z. B. `US-CA`) und `postal_code` an. Der Client sendet nur, was das Profil unter `tax.client_collects` nennt. Steht das Land in `markets_exclude` (Angebot oder `legal`), ist es ein Hochrisiko-Land ohne Freischaltung oder verbietet eine Markt-Regel den Inhalt, MUSS der Server mit `403 region_blocked` antworten.
2. `consents[].type`: `terms`, `privacy`, `digital_withdrawal_waiver`, `license_not_ownership`, `auto_renewal_terms`, `age_confirmation`, `parental_approval`, weitere mit `x-`. Der Client zeigt jede Pflicht-Zustimmung als eigenes, nicht vorangekreuztes Feld. Verlangt ein aktiviertes Profil eine Zustimmung, die der Server nicht anfordert (z. B. `digital_withdrawal_waiver` bei sofortiger Bereitstellung in der EU, `license_not_ownership` in `US-CA`), sperrt der Client den Kauf; er ergänzt sie nie selbst.
3. Die Antwort KANN `pre_contract` tragen (`[{"topic", "text"}]`); der Client zeigt die Blöcke unmittelbar über dem Knopf. Bei aktiviertem Profil kommt der Knopftext aus `purchase.confirm_labels` des Profils, in der Sprache der Oberfläche oder, wenn das Profil sie nicht hat, in der Landessprache.
4. `summary.totals.tax_lines` (`name`, `jurisdiction`, `rate`, `amount`; Summe = `tax`) und `summary.tax_country`. Weicht `tax_country` vom Land im Client ab, zeigt der Client das an. Der Client berechnet nie selbst Steuern.
5. `GET {me}/orders/{id}` trägt `withdrawal`: `{"right", "until", "lost", "lost_reason", "received_at"}`. Die Antwort auf `POST …/withdraw` MUSS `received_at` und `receipt` (Text der Eingangsbestätigung) enthalten; dieselbe Bestätigung sendet der Betreiber an die hinterlegte Adresse. Der Client zeigt bei `right: true` bis `until` die Widerrufsschaltfläche (Text aus `withdrawal_function.label` des Profils), sendet erst nach einem zweiten Schritt mit `confirm_label`, fragt keinen Grund ab und speichert die Bestätigung lokal und exportierbar.

*(Änderung 2027-01-I)* **Abonnements**

1. Angebote mit `subscription` MÜSSEN `period` tragen und SOLLEN `renewal` (`auto`, `manual`), `min_term`, `cancel_notice`, `trial` und `cancel` (`{"method": "in_client" | "url", "url"}`) nennen.
2. `GET {me}/subscriptions` liefert `id`, `offer`, `name`, `status` (`active`, `canceled`, `ended`, `past_due`), `current_period_end`, `next_charge`, `cancel`, `canceled_at`, `effective_at`.
3. `POST {me}/subscriptions/{id}/cancel` mit `Idempotency-Key` und `{"effective": "period_end"}` oder `"immediate"` (außerordentlich, nur mit `reason`). Die Antwort MUSS `received_at`, `effective_at` und `confirmation` enthalten. Ein Server, der Abos verkauft, MUSS diesen Endpunkt anbieten oder `cancel.method: "url"` mit einer ohne Anmeldung erreichbaren Adresse setzen.
4. Der Client zeigt in der Abo-Übersicht eine Kündigungsschaltfläche mit den Texten des Profils (DE: „Verträge hier kündigen“ → „jetzt kündigen“) und dazwischen nur eine Bestätigungsseite, keine Angebote zum Bleiben. Die Eingangsbestätigung speichert er wie beim Widerruf.

*(Änderung 2027-01-J)* **Einlösen:** `POST {me}/redeem` mit `Idempotency-Key` und `{"code": "…", "passphrase": "…"}` (`passphrase` nur, wenn verlangt). Der Server normalisiert den Code wie Lizenzschlüssel (Leerzeichen und Bindestriche entfernen, Großbuchstaben). Antwort ist der neue Entitlements-Kopf als DSSE-Hülle, im selben Format wie bei `GET {me}/entitlements`; die Liste lädt der Client wie dort über `items_hash`. Löst dasselbe Konto denselben Code erneut ein, antwortet der Server mit 200 und dem aktuellen Kopf. Fehler: 404 `not_found` (unbekannt), 409 `already_owned` (das Konto besitzt alles, was der Code gibt; der Code wird nicht verbraucht), 410 `code_exhausted`, 410 `code_expired` (abgelaufen, noch nicht gültig oder zurückgezogen), 403 `holder_not_allowed`, 403 `passphrase_required`, 403 `passphrase_invalid`, 429 `rate_limited` mit `Retry-After`.

Der Server MUSS Codes mit mindestens 64 Bit Zufall erzeugen, sie nur als Hash speichern, Passphrasen nur als Argon2id-Hash, und Versuche begrenzen: je Konto, je Adresse und je Code. Nach zu vielen Fehlversuchen an einem Code SOLL er diesen Code für alle pausieren und den Betreiber benachrichtigen. Er DARF nicht mitteilen, wie viele Versuche bleiben. Rechte aus Codes tragen `source: "redeem"` und, wenn der Stapel es festlegt, `valid_until`. Ein Code kann über einen FSIP-Link (A4, `unlock` mit `#c1.<Code>`) übergeben werden; der Client füllt dann nur das Eingabefeld vor.

Der Client und der Herausgeber von FSIP nehmen nie Geld entgegen. Zahlungsdaten DARF der Client nie verarbeiten.

## A9 Live-Hinweise, Fehler und Diagnose

### Abfragen und Live-Hinweise

- **Abfragen:** *(Änderung 2027-01-E)* Für den Server im Vordergrund SOLL der Client `timestamp.json` regelmäßig mit `If-None-Match` abfragen, im Rahmen von `poll.min_seconds` bis `poll.max_seconds` und mit zufälliger Streuung, nie häufiger als `poll.min_seconds` und nie häufiger als alle 60 Sekunden. Für alle anderen Server gilt:
  1. Ohne installierte Inhalte von diesem Server oder bei abgeschalteten Hintergrund-Updates DARF der Client den Server nicht ohne Handlung des Nutzers kontaktieren.
  2. Sonst DARF er `timestamp.json` höchstens stündlich abfragen und MUSS `poll.background_seconds` beachten. Der Referenz-Client fragt alle 6 Stunden und einmal nach dem Programmstart, jeweils zufällig gestreut.
  3. Diese Abfragen sind anonym. Live-Hinweise DARF er für Server im Hintergrund nicht offen halten.
  4. Den Entitlement-Kopf DARF er im Hintergrund höchstens einmal in 24 Stunden erneuern.
  5. Ein Client MUSS Hintergrundkontakt je Server abschaltbar machen.

  Vor jedem Download prüft er ohnehin, ob der Timestamp noch gültig ist.
- **Profil `live`:** `GET {pub}/events` liefert öffentliche Hinweise ohne Anmeldung, `GET {me}/events` persönliche Hinweise mit Anmeldung. Beide sind Server-Sent Events. Hinweise enthalten nie Daten, nur was neu zu laden ist:

```
id: 1931
event: entitlements.changed
data: {"revision": 41}
```

| Ereignis | Bedeutung |
| --- | --- |
| `snapshot.changed` | Katalog oder Releases neu |
| `entitlements.changed` | Berechtigungen neu, z. B. nach Kauf |
| `order.changed` | Bestellstatus geändert |
| `session.revoked` | Sitzung beendet, neu anmelden |
| `status.changed` | Wartung oder Störung |

- Der Server MUSS mindestens alle 30 Sekunden ein Lebenszeichen senden (Kommentarzeile). Bleibt es 45 Sekunden aus, fällt der Client auf Abfragen zurück.
- Der Server MUSS den persönlichen Strom schließen, wenn das Access-Token abläuft. Der Client verbindet sich mit einem neuen Token wieder und nutzt `Last-Event-ID`.
- Der Server DARF Verbindungen pro Konto und Adresse begrenzen und antwortet dann mit `429`.

### Last und Wiederholung *(Änderung 2027-01-E)*

1. Antwortet eine beliebige Adresse eines Servers (auch `{pub}`, `{chunks}`, `{realms}`) mit 429 oder 503, MUSS der Client den Header `Retry-After` (Sekunden oder HTTP-Datum) beachten und DARF diesen Host vorher nicht erneut anfragen. Einen Rumpf im Format Problem Details DARF er an diesen Adressen nicht voraussetzen.
2. Nach einem 429 oder 503 MUSS der Client die Zahl gleichzeitiger Abrufe an diesem Host mindestens halbieren (nicht unter 1) und DARF sie danach nur schrittweise wieder erhöhen.
3. Ohne `Retry-After` MUSS der Client Wiederholungen mit wachsendem, zufällig gestreutem Abstand ausführen: Wartezeit zufällig zwischen 0 und min(60 s, 1 s · 2^n) beim n-ten Fehlversuch in Folge.
4. Ein Client DARF Aufträge ohne Handlung des Nutzers (automatische Updates, Vorab-Downloads) nicht starten, solange der geprüfte Timestamp `status: "maintenance"` nennt oder die aktuelle Zeit im Fenster `maintenance` liegt. Bei `status: "degraded"` SOLL er sie aufschieben.
5. Automatische Updates nach einem neuen Snapshot MUSS der Client um eine zufällige Zeit zwischen 0 und `poll.max_seconds` verzögern.
6. Fehler 401 während eines Downloads sind kein dauerhafter Fehler: Der Client erneuert Token oder Zugriffszeichen einmal. Gelingt das nicht, wartet der Auftrag auf eine Anmeldung. Er DARF dafür nicht ohne Handlung des Nutzers eine Anmeldung starten.
7. Dauerhafte Fehler, die der Client nicht automatisch wiederholen DARF: ungültige Signatur, falscher Hash nach Regel 3 der Spiegel (A7), 403 mit `forbidden`, `entitlement_expired`, `entitlement_revoked`, `not_granted` oder `region_blocked`, 404 nach genau einem neuen Abgleich.

### Fehlerformat

Alle dynamischen Endpunkte MÜSSEN Fehler als Problem Details (RFC 9457) mit Medientyp `application/problem+json` liefern:

```json
{"type": "urn:fsip:error:entitlement-expired",
 "title": "Lizenz abgelaufen", "status": 403,
 "fsip_code": "entitlement_expired", "retryable": false,
 "user_action": "renew", "trace_id": "4bf92f3577b34da6a3ce929d0e0e4736"}
```

| `fsip_code` | Status | Bedeutung |
| --- | --- | --- |
| `version_unsupported` | 400 | Keine gemeinsame Protokollfassung |
| `invalid_request` | 400 | Anfrage fehlerhaft, z. B. Parameter oder Rumpf |
| `auth_required` | 401 | Anmeldung nötig |
| `insufficient_user_authentication` | 401 | Stärkere Anmeldung nötig |
| `forbidden` | 403 | Keine Berechtigung |
| `entitlement_expired` | 403 | Berechtigung abgelaufen |
| `region_blocked` | 403 | In dieser Region nicht verfügbar |
| `not_found` | 404 | Unbekannt |
| `already_owned` | 409 | Bereits gekauft |
| `price_changed` | 409 | Preis geändert, neu bestätigen |
| `save_conflict` | 409 | Spielstand auf dem Server geändert (A11) |
| `precondition_required` | 428 | If-Match fehlt |
| `order_expired` | 410 | Bestellung abgelaufen |
| `payment_failed` | 402 | Zahlung fehlgeschlagen |
| `rate_limited` | 429 | Zu viele Anfragen, `Retry-After` beachten |
| `maintenance` | 503 | Wartung, `Retry-After` beachten |

`user_action` sagt dem Client, was er anbieten soll: `login`, `step_up`, `renew`, `purchase`, `update_client`, `retry`, `contact_support`. `trace_id` folgt W3C Trace Context, damit Support-Anfragen zugeordnet werden können.

*(Änderung 2027-01-E)* Neue Codes:

| `fsip_code` | Status | Bedeutung |
| --- | --- | --- |
| `entitlement_revoked` | 403 | Recht beendet. Der Rumpf KANN `ended_reason` und `ended_at` tragen. `user_action`: `purchase`, `renew` oder `contact_support` |
| `not_granted` | 403 | Konto hat kein Recht an einem Inhalt mit öffentlichem Teaser |

*(Änderung 2027-01-J)* Codes zum Einlösen (A8):

| `fsip_code` | Status | Bedeutung |
| --- | --- | --- |
| `passphrase_required` | 403 | Der Code verlangt eine Passphrase |
| `passphrase_invalid` | 403 | Passphrase falsch. Der Rumpf nennt nie, wie viele Versuche bleiben |
| `code_exhausted` | 410 | Alle Einlösungen verbraucht |
| `code_expired` | 410 | Code abgelaufen, noch nicht gültig oder zurückgezogen |
| `holder_not_allowed` | 403 | Code gilt nicht für diese Art von Halter. `user_action`: `login` |

*(Änderung 2027-01-F)* Codes des Moduls `admin@1` (A14):

| `fsip_code` | Status | Bedeutung |
| --- | --- | --- |
| `admin_auth` | 401 | Signierte Anfrage fehlt, ist ungültig, zu alt, wiederholt, oder Kopplungscode ungültig |
| `invalid_path` | 400 | Pfad ist keine erlaubte inhaltsadressierte Datei |
| `hash_mismatch` | 422 | SHA-256 der Bytes passt nicht zum Namen |
| `too_large` | 413 | Datei oder Rumpf zu groß |
| `invalid_signature` | 422 | Signatur fehlt, gehört zu keinem Schlüssel der Root oder Schwelle nicht erreicht |
| `rollback` | 409 | Version kleiner als veröffentlicht oder Root-Kette verändert |
| `inconsistent` | 422 | Stand verweist auf Fehlendes oder ist nach A4/A6/A7 ungültig |
| `publish_in_progress` | 409 | Eine andere Veröffentlichung läuft |

Die Prüfung des Tokens MUSS vor jeder Auswertung von Bereich, Pfad oder Inhalt stehen. Ohne gültiges Token antwortet der Server unter `{realms}` und `{me}` immer mit 401, auch für Unbekanntes. `update_client` ist nur ein Hinweis an den Nutzer; FSIP aktualisiert keine Clients (C5).

### Diagnose

- **Profil `health`:** `GET {pub}/health` liefert den Zustand einzelner Dienste: `{"status": "degraded", "services": {"catalog": "ok", "auth": "ok", "content": "degraded", "commerce": "ok"}, "checked_at": "2026-12-11T10:00:00Z"}`. Jeder Wert ist `ok`, `degraded` oder `down`. `status` ist der schlechteste Wert aller Dienste, `checked_at` der Zeitpunkt der Prüfung. Dienste, die der Server nicht anbietet, fehlen. Weitere Dienste KANN er mit `x-`-Namen nennen.
- **Profil `telemetry`:** Das Manifest nennt unter `telemetry` Adresse, gesammelte Daten und Zweck. Der Client MUSS vor dem ersten Senden zustimmen lassen, getrennt für Messwerte und Absturzberichte. Absturzberichte MUSS der Nutzer vor dem Senden einsehen können, weil sie Speicherinhalte enthalten können. Format: OpenTelemetry (OTLP) für Messwerte, Minidump mit Metadaten für Abstürze.
- Verbindungstest und Diagnosepaket sind Client-Funktionen und stehen in Teil B, nicht im Protokoll.

## A10 Rechtsangaben und Meldungen

FSIP setzt kein Recht durch. Es sorgt dafür, dass Anbieter ihre Pflichten an einer festen Stelle erfüllen können und Nutzer die Angaben immer gleich finden. Welche Angaben wo Pflicht sind, steht im Konzept, Abschnitt „Rechtliches“.

### Block `legal` im Server-Manifest

```json
"legal": {
  "operator": {"name": "Firma GmbH", "form": "GmbH",
               "address": "Musterstr. 1, 12345 Musterstadt, DE",
               "email": "kontakt@firma.de", "phone": "+49 …",
               "register": "HRB 12345, AG Musterstadt", "vat_id": "DE123456789"},
  "country": "DE",
  "eu_representative": null,
  "contact_points": [{"for": "authorities", "email": "dsa@firma.de", "languages": ["de", "en"]},
                     {"for": "users", "email": "support@firma.de", "languages": ["de"]}],
  "terms_url": "https://firma.de/agb",
  "privacy_url": "https://firma.de/datenschutz",
  "transparency_report_url": null,
  "security_contact": "https://firma.de/.well-known/security.txt",
  "dmca_agent": null
}
```

- `operator.name`, `country` und mindestens ein Kontakt für Nutzer SOLLEN vorhanden sein. Server mit Zugang public oder public\_login, die geschäftsmäßig anbieten, MÜSSEN sie angeben.
- Die übrigen Felder SOLLEN gefüllt sein, wo das Recht des Sitzlandes oder der Zielmärkte sie verlangt.
- Wie ein Client mit fehlenden Angaben umgeht, regelt das Protokoll nicht. Der Referenz-Client nutzt dafür Länderprofile (Teil B).

### Angaben pro Inhalt und Angebot

- `age_ratings`: Liste der Altersfreigaben, Aufbau siehe Abschnitt „Altersfreigaben“ unten. `adult_only: true` für Angebote nur für Erwachsene.
- `seller`: weicht der Verkäufer vom Server-Betreiber ab (Marktplatz), MÜSSEN dessen Name, Anschrift und Kontakt angegeben sein.
- `support_until`: bis wann Updates und Sicherheitsupdates zugesagt sind.
- `sbom_url`: Liste der enthaltenen Softwarebestandteile (z. B. CycloneDX oder SPDX).
- Preise in Angeboten tragen price\_type (gross oder net) und eine Währung. Angebote an Verbraucher MÜSSEN Bruttopreise nennen. *(Änderung 2027-01-I: Preisart nach Recht des Ziellandes, siehe A8 Nr. 1.)*

*(Änderung 2027-01-I)* **Erweiterung des Blocks `legal`** (alle Felder KANN/SOLL, rückwärtskompatibel): `profiles` (erklärte Länderprofile `[{"code", "version"}]`), `operator.tax_ids` (`[{"scheme", "value"}]`, Schemata `eu_vat`, `de_widnr`, `gb_vat`, `es_nif`, `it_piva`, `fr_siren`, `ca_gst`, `ca_qst`, `mx_rfc`, `jp_invoice`, `ru_inn`, `x-…`; `vat_id` bleibt lesbar und gilt als `eu_vat`), `operator.legal_representatives`, `operator.capital`, `operator.supervisory_authority`, `representatives` (`[{"for": "dsa" | "gdpr" | "uk_gdpr" | "x-…", …}]`, ersetzt `eu_representative`), `editorial_responsible`, `publication_director`, `hosting_provider`, `youth_protection_officer`, `privacy_officer`, `privacy_requests_url`, `privacy_choices` (`do_not_sell_url`, `honors_gpc`), `data_locations`, `accessibility_statement_url`, `commerce_disclosure_url` (Japan), `refund_policy_url`, `withdrawal_url`, `cancel_url`, `dispute_resolution`, `dsa` (`hosting`, `platform`, `size`), `export` (`notice`, `sanctions_policy_url`), `markets_exclude`. Einen Link zur EU-Plattform für Online-Streitbeilegung gibt es nicht mehr (eingestellt zum 20.07.2025). Der Client zeigt alle vorhandenen Angaben auf einer Seite „Anbieter und Recht“, die von jeder Store-Ansicht in höchstens zwei Schritten erreichbar ist, und öffnet Adressen erst nach Anzeige des Hosts.

### Altersfreigaben

Ein Inhalt trägt eine Liste `age_ratings`, eine Angabe pro System. Der Client wählt die passende für das Land des Nutzers.

```json
"age_ratings": [
  {"system": "USK", "regions": ["DE"], "content_kind": "game",
   "type": "min_age", "value": "16", "min_age": 16, "binding": "legal",
   "descriptors": ["usk:violence"],
   "interactive_elements": ["in_app_purchases", "random_items", "chat"],
   "source": {"method": "iarc", "certificate": "…", "issued": "2026-09-01",
              "manifest": "sha256:…"},
   "label": {"text": {"de": "USK ab 16 Jahren"}, "icon": "client"}},
  {"system": "PEGI", "regions": ["EU", "GB", "MK", "TR"], "type": "min_age",
   "value": "16", "min_age": 16, "binding": "advisory",
   "source": {"method": "iarc", "certificate": "…"},
   "label": {"text": {"en": "PEGI 16"}, "icon": "client"}}]
```

| Feld | Bedeutung |
| --- | --- |
| `system` | USK, FSK, PEGI, ESRB, IARC, ACB, ClassInd, GRAC, CERO, RARS, GSRR, BBFC, Kijkwijzer, MK-AVMU u. a.; weitere mit `x-` |
| `regions` | Ländercodes, Gruppen wie `EU` oder `*` für „überall sonst“ |
| `type` | `min_age` (ab X), `range` (von–bis, z. B. 7–9 nur mit Erwachsenem), `guidance` (Begleitung empfohlen), `adult_only`, `refused` (verboten), `pending` (Prüfung läuft), `unrated` (nicht geprüft), `exempt` (Info- oder Lehrprogramm) |
| `value` | Originalkennzeichen, z. B. `M`, `12A`, `MA15+` |
| `min_age`, `max_age` | Zahl für Jugendschutzfilter, unabhängig vom System |
| `accompanied` | Optional: ab welchem Alter mit Begleitung erlaubt |
| `binding` | `legal` (gesetzliche Grenze) oder `advisory` (Empfehlung) |
| `descriptors`, `interactive_elements` | Gründe und Funktionen wie In-Game-Käufe, Zufallsobjekte, Chat, Standortweitergabe |
| `source` | `authority`, `iarc`, `self` (Selbsteinstufung, MUSS als solche angezeigt werden) oder `store_survey`; Zertifikat und Bindung an ein Release-Manifest, weil Kennzeichen nur für die geprüfte Version gelten |
| `label` | `text` ist Pflicht (Text der Einstufung in mindestens einer Sprache). `badge` (KANN): Bild des offiziellen Kennzeichens, siehe „Kennzeichen-Bild“. Das frühere Feld `icon` entfällt *(Änderung 2027-01-E)* |

**Auswahl im Client:** Erst ein Eintrag mit genau dem Land des Nutzers, dann eine Gruppe, dann `*`. Bei mehreren Treffern gewinnt `legal` vor `advisory` und eine Behörde vor IARC vor Selbsteinstufung. Findet sich nichts, gilt der Inhalt als `unrated` und wird als „nicht geprüft“ angezeigt. Wie mit `unrated` umzugehen ist, regeln die Länderprofile (Teil B): In Deutschland zum Beispiel wie 18+ behandeln oder ausblenden, wie es Steam dort seit 2024 tut. `refused` bietet der Client im betroffenen Land nie an.

**Zielgruppe ist etwas anderes:** „Für Kinder bis 12“ ist keine Altersgrenze, sondern eine Zielgruppe. Dafür gibt es das getrennte Feld `target_audience` mit `min_age` und `max_age`.

**Hinweise für Betreiber:** IARC-Freigaben erzeugt nur ein bei IARC lizenzierter Store. Ein FSIP-Server, der IARC nutzen will, muss selbst Lizenznehmer werden. Offizielle Symbole (USK, ESRB, BBFC u. a.) sind geschützte Marken und dürfen nur mit Lizenz angezeigt werden, deshalb ist der Text immer Pflicht. In Nordmazedonien müssen Video-Inhalte im Katalog ein eigenes Kennzeichen der Medienbehörde neben dem Titel tragen. Für Spiele gilt dort PEGI.

### Kennzeichen-Bild und Anzeige *(Änderung 2027-01-E)*

```json
{"system": "USK", "regions": ["DE"], "content_kind": "game",
 "type": "min_age", "value": "16", "min_age": 16, "binding": "legal",
 "descriptors": ["usk:violence"], "interactive_elements": ["in_app_purchases", "chat"],
 "source": {"method": "authority", "certificate": "…", "issued": "2026-09-01", "manifest": "sha256:…"},
 "label": {"text": {"de": "USK ab 16 Jahren"},
           "badge": {"asset": "sha256:…", "width": 256, "height": 256,
                     "alt": {"de": "Offizielles Alterskennzeichen: USK ab 16 Jahren"}}}}
```

| Feld | Bedeutung |
| --- | --- |
| `label.badge.asset` | MUSS. Hash einer Datei unter `assets/` desselben Baums wie die Produktseite. Format PNG, höchstens 512 × 512 Pixel, höchstens 256 KiB |
| `label.badge.alt` | MUSS. Alt-Text in mindestens den Sprachen von `label.text`. Er MUSS System und Stufe nennen |
| `label.badge.width`, `height` | MUSS. Größe in Pixeln |

1. Ein Server DARF `badge` nur liefern, wenn `source.method` `authority` oder `iarc` ist und `source.certificate` gesetzt ist. Mit dem Bild erklärt der Betreiber, zur Nutzung des Kennzeichens für diesen Inhalt berechtigt zu sein. Die Verantwortung liegt bei ihm.
2. Der Client MUSS `badge` ignorieren, wenn Regel 1 nicht erfüllt ist, wenn `type` einer von `pending`, `unrated`, `refused`, `exempt` ist, wenn `alt` fehlt oder wenn das Bild Format oder Grenzen verletzt.
3. Der Client MUSS zu jeder angezeigten Einstufung einen selbst erzeugten Text aus `system` und `value` beziehungsweise `min_age` zeigen, auch wenn er ein Bild zeigt. Für Jugendschutzfilter zählen nur die strukturierten Felder, nie das Bild.
4. Der Client DARF ein Kennzeichen-Bild nur für die nach „Auswahl im Client“ gewählte Einstufung zeigen, ohne es zu verändern außer zu skalieren. Er DARF es auf der Produktseite und in Listen zeigen. Ein Client KANN statt des Bilds des Servers ein lokal installiertes Kennzeichen-Paket verwenden, für das sein Betreiber das Nutzungsrecht hat.
5. Der Client MUSS die Herkunft der Einstufung anzeigen (`authority`, `iarc`, `self`, `store_survey`).
6. Liegt keine Einstufung vor, SOLL der Client keine Plakette und kein „nicht geprüft“ als Kennzeichen zeigen. Wie `unrated` intern zu behandeln ist (Jugendschutzfilter, Länderprofile), bleibt davon unberührt; der Client SOLL den Grund als Text nennen („Für dieses Land liegt keine Einstufung vor“).
7. Ein Client KANN `badge` nie anzeigen. Policy und Länderprofile KÖNNEN es abschalten.
8. Eigene Darstellungen eines Clients DÜRFEN offizielle Kennzeichen nicht nachbilden, solange der Herausgeber des Clients dafür keine Lizenz hat. `descriptors` SOLLEN stabile Codes tragen (z. B. `usk:violence`); unbekannte Codes zeigt der Client als Text.

Offizielle Kennzeichen (USK, FSK, PEGI, ESRB, BBFC u. a.) sind geschützte Zeichen. Der Referenz-Client zeigt deshalb eigene, neutrale Plaketten aus Text, ein lokal installiertes Kennzeichen-Paket mit Nutzungsrecht oder das vom Server gelieferte `label.badge`. In Deutschland vergibt die USK Kennzeichen für Spiele, die FSK für Filme; das FSK-„keine Kennzeichnung“ (jugendgefährdend) ist kein „ab 18“ und wird wie `refused` behandelt.

### Meldungen (Profil `reports`)

`POST {pub}/reports` nimmt Meldungen über rechtswidrige Inhalte an, mit oder ohne Anmeldung:

```json
{"item": "de.indie.game", "reason": "copyright",
 "explanation": "…", "location": "description",
 "reporter": {"name": "…", "email": "…"},
 "good_faith": true}
```

Die Antwort enthält `report_id` und Eingangsbestätigung. `GET {pub}/reports/{id}` liefert den Stand. `reason` ist einer von `copyright`, `trademark`, `illegal`, `malware`, `minors`, `privacy`, `other`. Der Server MUSS Meldungen ohne Anmeldung pro Adresse begrenzen und DARF eine Bestätigung der E-Mail-Adresse verlangen. Wie und wo ein Client „Inhalt melden“ anbietet, ist seine Sache.

## A11 Erweiterungspunkte

FSIP lässt sich erweitern, ohne dass alte Clients brechen. Dafür gibt es vier feste Stellen.

**1. Eigene Felder:** Felder mit Präfix `x-<anbieter>-` (z. B. `x-firma-kostenstelle`) darf jeder setzen. Clients ignorieren sie, außer sie kennen sie.

**2. Neue Profile, Inhaltsarten und Bausteine:** kommen nur über die Spezifikation dazu, nach einem öffentlichen Änderungsvorschlag. Bis dahin laufen Versuche unter `x-`-Namen.

**3. Nachweise (`attestations`):** Das Format für Prüfsiegel und Herausgeber-Bestätigungen. Wer sie ausstellt, regelt Teil B, nicht das Protokoll.

Ein Nachweis ist eine DSSE-Hülle mit dem payloadType application/vnd.in-toto+json und einer in-toto-Aussage (Statement v1) als Inhalt:

```json
{"_type": "https://in-toto.io/Statement/v1",
 "subject": [{"name": "de.indie.game@42",
              "digest": {"sha256": "<hash des Release-Manifests>"}}],
 "predicateType": "urn:fsip:attestation:content-scan",
 "predicate": {"server": "sha256:<server-id>",
               "issuer": "pruefstelle.example",
               "result": "pass", "method": "multi-engine-scan+sandbox",
               "criteria_url": "https://pruefstelle.example/kriterien/v3",
               "issued_at": "2026-12-10T12:00:00Z",
               "expires": "2027-12-10T12:00:00Z",
               "revocation_url": "https://pruefstelle.example/revoked.json"}}
```

- Typen: `domain` (Server gehört zur Domain), `publisher` (Organisation bestätigt), `content-scan` (automatisch geprüft), `manual-review` (von Menschen geprüft). Weitere mit `x-`.
- Ein Nachweis für Inhalte MUSS an genau ein Release-Manifest gebunden sein. Für ein neues Release braucht es einen neuen Nachweis.
- Nachweise stehen in der Produktseite (`attestations`) oder für den ganzen Server im Manifest.
- Wem ein Client als Aussteller vertraut, bestimmt allein seine eigene Liste (Teil B) oder die Policy, nie der Nachweis selbst. Der Client prüft Signatur, Ablauf und Sperrliste.

**4. Externes DRM für `media`:** Ein Server KANN ein fremdes Kopierschutzsystem beschreiben. FSIP definiert nur die Beschreibung, nicht den Schutz:

```json
"drm": {"system": "widevine", "license_url": "https://lic.anbieter.de/wv",
        "stream": {"format": "dash", "url": "https://cdn.anbieter.de/film.mpd"}}
```

Ein Client, der das System nicht unterstützt, zeigt „Auf diesem Gerät nicht abspielbar“. Kein Client MUSS DRM unterstützen.

### Module mit eigener Fassung

| Modul | Inhalt | Stand |
| --- | --- | --- |
| `cloud_saves@1` | Spielstände als Slots aus Manifest und Datenstücken wie bei Releases, Konflikte über `If-Match` (siehe unten) | In dieser Fassung |
| `achievements@1` | Erfolge und Statistiken | Eigene Spezifikation, später |
| `views@1` | Eigene Ansichten aus Bausteinen mit Formularen | Eigene Spezifikation, später |

News sind kein Modul: Ein Server bietet sie als Inhalt der Art `feed` an. Bewertungen, Kommentare und Kontoverwaltung sind bewusst kein Teil von FSIP.

*(Änderung 2027-01-G)* Ebenfalls bewusst kein Teil von FSIP: Freundeslisten, Online-Status, Chat und Overlay (früher als `social@1` vorgesehen) sowie Nutzer-Uploads wie Workshop oder Mods von Nutzern (früher `ugc@1`). Plattformen können solche Dienste selbst anbieten, z. B. über Kontoverknüpfung, Links in ihre eigenen Dienste oder eine Begleit-App, die als gewöhnlicher FSIP-Inhalt ausgeliefert wird.

**Regel für Erweiterungen (2027-01-G):** Kernfunktionen – Entdecken, Prüfen, Anmelden, Berechtigungen, Kaufen, Herunterladen, Installieren, Aktualisieren, Deinstallieren – DÜRFEN NIE von einem `x-`-Profil oder einer anderen herstellerspezifischen Erweiterung abhängen. Ein Client, der keine Erweiterung kennt, MUSS diese Funktionen vollständig nutzen können. Erweiterungen DÜRFEN zusätzliche Anzeigen oder Dienste anbieten, aber keine Pflichtschritte.

**Konten, Berechtigungen und Zahlung außerhalb von FSIP (Klarstellung 2027-01-G):** Wie ein Server entscheidet, wer was darf, ist seine Sache (Kontoverwaltung, Shop, Abo-System, Verzeichnisdienst einer Uni oder Firma). FSIP legt nur die Schnittstelle fest: Anmeldung über den Anmeldedienst des Servers (A5), signierte Berechtigungen (A8) und Zahlung über einen vom Server gelieferten Link (`hosted_url`) oder einen externen Shop mit Lizenzschlüssel. Anwendungen, die zur Laufzeit selbst mit dem Anbieter sprechen wollen (z. B. Mehrspieler-Anmeldung, Käufe im Spiel), KÖNNEN sich direkt beim selben Anmeldedienst des Servers anmelden; der Client ist daran nicht beteiligt.

### Modul cloud\_saves@1

Ein Server mit Profil `cloud_saves` speichert Spielstände und Einstellungen je Konto und Inhalt in Slots. Ein Slot ist ein kleines Manifest mit Datenstücken wie bei Releases.

| Endpunkt | Zweck |
| --- | --- |
| `GET {me}/saves/{item}` | Liste der Slots: `{"slots": [{"slot", "etag", "updated", "device", "size"}]}` |
| `GET {me}/saves/{item}/{slot}` | Slot-Manifest, mit Header `ETag` |
| `PUT {me}/saves/{item}/{slot}` | Slot-Manifest speichern; MUSS `If-Match` tragen, für einen neuen Slot `If-None-Match: *` |
| `DELETE {me}/saves/{item}/{slot}` | Slot löschen; MUSS `If-Match` tragen |
| `PUT {me}/saves/{item}/chunks/{hash}` | Datenstück hochladen; der Server prüft den Hash |
| `GET {me}/saves/{item}/chunks/{hash}` | Datenstück laden |

```json
{"module": "cloud_saves@1", "item": "de.indie.game", "slot": "autosave",
 "updated": "2026-12-11T09:00:00Z", "device": "Annas Laptop", "size": 1048576,
 "files": [{"base": "user_data", "path": "Indie/Game/save1.dat", "size": 1048576,
            "chunks": [{"hash": "sha256:…", "plain_hash": "sha256:…",
                        "size": 1048576, "encoding": "zstd"}]}]}
```

- `slot` hat 1 bis 64 Zeichen aus `A–Z`, `a–z`, `0–9`, `.`, `_`, `-`. `ETag` ist undurchsichtig und stark (RFC 9110).
- `base` und `path` MÜSSEN innerhalb der `save_paths` des Inhalts liegen, Pfadregeln wie in A7. Andere Pfade schreibt der Client beim Wiederherstellen nie.
- `encoding` ist `identity` oder `zstd`. Ein Datenstück DARF höchstens 16 MiB groß sein, ein Slot höchstens 256 MiB und 1.000 Dateien. Kleinere Grenzen KANN der Server im Server-Manifest unter `cloud_saves.max_slot_size` und `cloud_saves.max_slots` nennen.
- Der Client lädt erst fehlende Datenstücke hoch, dann das Manifest. Ein Manifest mit Datenstücken, die der Server nicht hat, lehnt er mit `400 invalid_request` ab.
- Der Client gleicht nur ab, wenn die App nicht läuft: vor dem Start laden, nach dem Beenden hochladen.

Konflikte: Passt `If-Match` nicht, antwortet der Server mit `409 save_conflict`. Der Fehler enthält zusätzlich `current` (das Slot-Manifest auf dem Server mit seinem `etag`) und `rejected` (das gesendete Manifest). Fehlt `If-Match` bzw. `If-None-Match`, antwortet er mit `428 precondition_required`.

```json
{"type": "urn:fsip:error:save-conflict", "title": "Spielstand geändert", "status": 409,
 "fsip_code": "save_conflict", "retryable": false,
 "current": {"etag": "\"7f3a\"", "manifest": {…}},
 "rejected": {…}}
```

Der Client überschreibt nie still. Er zeigt beide Stände mit Zeit, Gerät und Größe und fragt den Nutzer: Server-Stand übernehmen, eigenen Stand behalten (neuer `PUT` mit `If-Match` = `current.etag`) oder beide behalten (eigener Stand als neuer Slot).

## A12 Gegenseitige Prüfung von Client und Server

Die beiden Richtungen sind nicht gleich stark prüfbar. Das Protokoll ist so gebaut, dass die Sicherheit nie davon abhängt, dass die Gegenseite ehrlich ist.

**Client prüft Server: vollständig.** TLS, Server-ID, Root-Kette, `origins`, Signaturen jeder Datei, Hash jedes Datenstücks und optional die Herausgeber-Signatur. Damit ist die Kette vom Herausgeber bis zur installierten Datei Ende zu Ende gesichert, egal über welches CDN oder welchen Spiegel die Daten laufen.

**Server prüft Client: nur eingeschränkt möglich.** Ein Server kann über ein offenes Netz nicht beweisen, dass am anderen Ende ein echter, unveränderter Client läuft. Jede Angabe des Clients über sich selbst lässt sich fälschen. Deshalb gilt:

1. Der Server MUSS jeden Client als nicht vertrauenswürdig behandeln und alle Rechte selbst prüfen (D2). Was der Client anzeigt oder prüft, ist für den Server nie ein Beweis.
2. Was der Server sicher prüfen kann: dass Anfragen von derselben Client-Installation kommen wie bei der Anmeldung (DPoP-Bindung), und bei verwalteten Geräten, dass es ein Gerät der Organisation ist (Gerätezertifikat per mTLS).
3. Der Client SOLL sich mit dem Header `FSIP-Client` (Name und Version) melden. Das dient nur Statistik und Fehlersuche, nie einer Sicherheitsentscheidung.

**Optional für Organisationen: Geräte-Attestierung (Modul `attestation@1`).** Eine Firma KANN verlangen, dass das Gerät seinen Zustand über die Hardware bestätigt (TPM unter Windows, Secure Enclave unter macOS), etwa „verwaltet, verschlüsselt, aktuell“. Das läuft über den Identity-Provider der Firma (z. B. „conforme Geräte“ in Entra ID) und landet als Angabe im Token. Für offene öffentliche Server ist das bewusst nicht vorgesehen: Es würde jeden eigenen oder Open-Source-Client aussperren, also genau das, was das Protokoll ermöglichen soll.

**Konformität sichtbar machen:** Ob ein Client oder Server korrekt umgesetzt ist, zeigen die Konformitätstests (C4, D3). Ein bestandener Test KANN als Nachweis vom Typ `x-conformance` veröffentlicht werden. Er hilft Nutzern bei der Auswahl, ersetzt aber nie die Prüfungen im laufenden Betrieb.

## A13 Präzisierungen aus der Referenz-Implementierung

Beim Bau des Kerns sind Stellen aufgefallen, die zwei Implementierungen unterschiedlich lesen könnten. Die folgenden Festlegungen sind normativ und gehen den früheren Abschnitten vor, wo sie diese genauer machen.

1. **Fach im Snapshot-Baum:** Der Fachindex auf Ebene i ergibt sich aus SHA-256 des logischen Namens (UTF-8), gelesen als vorzeichenlose Zahl in gemischter Basis über die `fanout`-Werte, beginnend mit den höchstwertigen Bits. Bei `fanout: [256]` ist das genau das erste Byte, wie bei Manifest-Teilen.
2. **Delta-Kette:** Die signierte Wurzel nennt statt nur `prev` die Liste `deltas` mit bis zu 32 Einträgen `{from, to, hash}`, neueste zuerst. Nur so sind ältere Deltas ebenfalls durch die Signatur gebunden.
3. **Verschlüsselung von Datenstücken:** Als zusätzliche authentifizierte Daten (AAD) gilt `fsip chunk v1|<item>|<key_id>`. Die Nonce aus `plain_hash` macht die Verschlüsselung absichtlich deterministisch, damit unveränderte Stücke über Updates gleich bleiben. Folge: Wer zwei Stücke desselben Inhalts und Schlüssels vergleicht, sieht, ob sie gleich sind. Das ist bewusst in Kauf genommen.
4. **Rollout:** `seq` geht als Dezimalzahl ohne Trennzeichen in den Hash ein.
5. **Gesicherte Zeit:** Zurückstellen wird nur gegen die höchste je gesehene Rechnerzeit erkannt, nicht gegen die Serverzeit. Eine vorgehende Serveruhr gilt nicht als Zurückstellen.
6. **Ablauf des Server-Manifests:** Das Server-Manifest hat wie alle `targets`-Dateien kein eigenes `expires`. Steht eines darin, ignoriert der Client es.
7. **Snapshot-Version:** `timestamp.snapshot.version` MUSS gleich `version` der verwiesenen Wurzel sein.
8. **Manifest-Bindung:** `item`, `seq` und `target` im Manifest-Kopf MUSS der Client immer gegen den Eintrag der Release-Liste prüfen, nicht nur bei Delegation.
9. **origins mit Port:** Ein Eintrag ohne Port gilt nur für 443.
10. **Sprachauswahl:** Die Ersatzkette endet bei `default`, dann `en`, dann dem ersten Eintrag.
11. **Kanonische Formen:** Layout-Quellen haben die Form `{"kind": "query", "filter": …, "limit": …}`. Altersfreigaben stehen immer in der Liste `age_ratings`. Das Ereignis `entitlements.changed` trägt `revision`. Clients DÜRFEN ältere Formen lesen, Server MÜSSEN die kanonischen schreiben.
12. **Policy-Format:** Die Policy ist eine JSON-Datei nach dem Schema `policy` im Schema-Paket, mit sicheren Standardwerten für alles, was fehlt. Sie gehört zu Teil C (Client), nicht zum Protokoll zwischen Client und Server.

*(Änderung 2027-01-E)* Zu A13 Nr. 11: Das Feld `label.icon` wird nicht mehr geschrieben (A10 „Kennzeichen-Bild und Anzeige“).

*(Änderung 2027-01-E)* **Policy-Felder (Vorschlag der Referenz-Implementierung, A13 Nr. 12):**

```json
{"entitlements": {"auto_remove": false},
 "updates": {"hide_outdated_start": false,
             "window": {"from": "22:00", "to": "06:00"},
             "max_kbps": null, "metered": "defer", "max_active_jobs": 1,
             "background_check_hours": 6, "background_servers": "installed"},
 "ui": {"server_rating_badges": true}}
```

- `entitlements.auto_remove` (Standard `false`): erlaubt die Deinstallation ohne Handlung des Nutzers bei `on_revoke: "remove"`, nur für Server unter `servers.managed`. `entitlements.allowed_on_revoke` entfällt.
- `updates.hide_outdated_start` (Standard `false`) ersetzt `updates.allow_outdated_start`: blendet „Ohne Update starten“ aus, sperrt aber nichts.
- `updates.window` gilt für automatische Aufträge, Ortszeit; Sicherheits-Updates ignorieren es. `metered`: `defer` (Standard) oder `allow`. `max_active_jobs`: 1 bis 3.
- `updates.background_check_hours`: 1 bis 168. `updates.background_servers`: `installed` (Standard), `managed_only` oder `none`.
- `ui.server_rating_badges`: Kennzeichen-Bilder der Server zeigen (Standard `true`).

*(Änderung 2027-01-H)* **Policy für Store-Gestaltung (`look@1`, A15):**

```json
{"ui": {"store_look": {"level": "full", "video": true, "custom_fonts": true,
                       "unverified": "static", "max_bytes": 25165824, "user_can_change": true}}}
```

- `level`: `full` (Standard), `static` (keine Bewegung, kein Video), `colors` (nur Akzent, Schema, Logo), `off`. Die strengere von Policy und Nutzer-Einstellung gilt.
- `video`, `custom_fonts` (Standard `true`): Videos bzw. Schriften aus Stores erlauben.
- `unverified`: Stufe für Stores, deren Server-ID nicht bestätigt ist: `full`, `static` (Standard), `off`.
- `max_bytes`: Obergrenze für Dateien des Looks je Store (Standard 24 MiB).
- `user_can_change` (Standard `true`): Nutzer dürfen die Einstellungen „Store designs“ ändern; sonst zeigt der Client sie nur an.

*(Änderung 2027-01-H)* **Präzisierungen zu `look@1` aus der Referenz-Implementierung:**

1. Der gemeinsame Prüfer `fsip-look` (Fassung 1) wird von Client, CLI, Studio und Server verwendet; der aufgelöste Look trägt die Fassung (`checker`).
2. Eigene Schriften (Asset `font`): Der Referenz-Client prüft den WOFF2-Kopf und das Tabellenverzeichnis, baut die Schrift aber nicht neu auf und verwendet deshalb vorerst immer die Ersatzschrift (`look.font.disabled`, A15 Nr. 7). Mitgeliefert sind aus `fonts@1`: `inter`, `atkinson_mono`, `fraunces`, `space_grotesk`, `bebas_neue`, `nunito`, `pixelify`.
3. Gezeichnete Effekte aus `fx@1`: `snow`, `stars`, `grain`, `waves`, `light_rays`, `particles_soft`, `scanlines`, `grid_floor`, `vignette`, `aurora`; für die übrigen gilt `fallback`.
4. Kontrast über Effekten: Der Prüfer rechnet mit der Abdeckung je Effekt statt mit „beliebiger Helligkeit“; `vignette` dunkelt nur ab. Bei sehr breitem Helligkeitsbereich des Untergrunds (Spanne über 0,35) überspringt er Stufe 1 der Korrekturleiter. Schutzplatten sind unsichtbar, wenn der Untergrund ruhig ist (Spanne unter 0,12, kein Video, kein Effekt), sonst zu 0,92 deckend.
5. Videos prüft die Oberfläche vor dem ersten sichtbaren Bild auf Blitze (Stichproben, Auswertung im Kern); bei Befund bleibt das Standbild.
6. Rasterbilder liefert der Kern als neu kodiertes PNG bzw. APNG aus (aus PNG/APNG, WebP und JPEG).
7. Noch nicht umgesetzt: die Auslöser `press` und `pointer`, Laufzeitwächter nach Bildrate (A15 Nr. 8 setzt die Budgets fest, nicht adaptiv). *(Änderung 2027-01-K1)* Die Layout-Erweiterungen aus A6 sind umgesetzt (A6 „Gestaltete Seiten“); `marquee` meldet sich beim Bewegungsregler der Bühne wie ein Video an.
8. *(Änderung 2027-01-K2)* Knopf-Stile wirken im Referenz-Client auf den Hauptknopf (auch kompakt auf Kacheln, Pfeil „▾“), das „…“-Menü und ruhige Aktionen (`secondary`) sowie Verweise und Kategorie-Chips in Layout-Bausteinen (`link`). Fläche und Neun-Teile-Bild liegen hinter der Beschriftung; Formen mit Ecken zeichnen Schatten als Schlagschatten der Form.

## A14 Verwaltung (`admin@1`) *(Änderung 2027-01-F)*

`admin@1` ist ein optionales, offenes Modul, über das ein Verwaltungsprogramm (z. B. FSIP Studio, `fsip push` in einer CI) fertig signierte Dateien auf einen Server lädt und Konten, Meldungen und Statistiken bearbeitet. Damit funktioniert jedes Admin-Werkzeug mit jedem Server, der das Modul anbietet. Clients (Teil C) kennen das Modul nicht.

**Grundsatz: Signiert wird beim Betreiber, nicht auf dem Server.** Root-, `targets`- und Herausgeber-Schlüssel verlassen den Rechner des Betreibers nie. Das Admin-Werkzeug packt, verschlüsselt und signiert lokal und lädt nur fertig signierte Dateien hoch. Der Server prüft alles wie ein Client, bevor er es sichtbar macht. Ein Admin-Schlüssel berechtigt zum Hochladen, nicht zum Signieren: Wer Server oder Admin-Schlüssel stiehlt, kann keine Inhalte im Namen des Betreibers veröffentlichen.

### Basisadresse und Sichtbarkeit

1. Die Basisadresse `{admin}` (z. B. `https://store.example:8444/` oder `https://store.example/fsip-admin`) nennt der Betreiber dem Werkzeug direkt. Sie DARF NICHT im Server-Manifest stehen und DARF NICHT unter `{pub}`, `{me}`, `{chunks}` oder `{realms}` liegen. Der Server SOLL sie auf einem eigenen Port oder einem frei wählbaren Pfad anbieten und KANN sie auf Adressbereiche beschränken (IP-Allowlist).
2. Alle Antworten tragen `Cache-Control: no-store`. Fehler sind Problem Details (A9).
3. `GET {admin}/hello` ist ohne Anmeldung erreichbar und liefert `{"module": "admin@1", "instance": "<id>", "server_id": "sha256:…" | null, "server_time": "…"}`. `instance` ist eine zufällige, dauerhafte Kennung des Servers (bei mehreren Instanzen dieselbe); sie bindet signierte Anfragen an genau diesen Server.

### Admin-Schlüssel und Anmeldung

1. Jedes Werkzeug hat ein eigenes Ed25519-Schlüsselpaar (Admin-Schlüssel). Der Server kennt nur die öffentlichen Schlüssel, je mit Name, Rolle und Zeitpunkt der Registrierung. Schlüssel-ID wie A1 (SHA-256 der 32 Bytes, Hex).
2. **Signierte Anfrage (Pflicht):** Jede Anfrage außer `hello` trägt
   `Authorization: FSIP-Admin keyid="<hex>", ts="<Unix-Sekunden>", nonce="<16–64 Zeichen base64url>", sig="<base64url, 64 Bytes>"`.
   Signiert werden die UTF-8-Bytes von

   ```text
   fsip-admin-v1
   <instance>
   <METHOD>
   <Pfad mit Query relativ zu {admin}, z. B. /blobs/missing>
   <ts>
   <nonce>
   <SHA-256 des Rumpfs, Hex (leerer Rumpf: Hash der leeren Bytes)>
   ```

   Der Server MUSS prüfen: Schlüssel registriert, Signatur gültig, `ts` höchstens 60 Sekunden von seiner Uhr entfernt, `nonce` in den letzten 120 Sekunden für diesen Schlüssel nicht gesehen (gemeinsamer Zustandsspeicher, damit mehrere Instanzen Wiederholungen erkennen), Rumpf-Hash passend. Jeder Fehler ergibt `401 admin_auth`; der Grund steht nur im Protokoll des Servers.
3. **mTLS (KANN):** Ein Server KANN auf dem Admin-Port zusätzlich ein Client-Zertifikat verlangen. Es ersetzt die signierten Anfragen nicht; Werkzeuge MÜSSEN signierte Anfragen beherrschen.
4. **Registrierung:** Ein Schlüssel kommt entweder am Server selbst dazu (Kommandozeile, Assistent) oder über einen **Kopplungscode**: einmalig, höchstens 15 Minuten gültig, mindestens 80 Bit Zufall, beim Server nur als Hash gespeichert. `POST {admin}/pair` mit `{"code", "name", "public": "<Base64, 32 Bytes>"}`, signiert mit dem neuen Schlüssel (Besitznachweis). Der Code wird atomar verbraucht; ein zweiter Versuch mit demselben Code und abgelaufene Codes ergeben `401 admin_auth`. Fehlversuche begrenzt der Server je Adresse (Referenz: 5 je Minute). Die Antwort nennt `key_id`, `role`, `server_id` und `instance`; das Werkzeug MUSS `server_id` mit der eigenen Server-ID vergleichen, sobald der Server eine hat.
5. **Rollen:**

| Rolle | Darf |
| --- | --- |
| `owner` | alles, auch Admin-Schlüssel, Kopplungscodes und Prüfprotokoll |
| `publisher` | Dateien hochladen und veröffentlichen, aber nur Änderungen an den Inhalten in `items` (Produktseite, Release-Liste und deren Einträge in Katalog und Suchdaten); keine Root, kein Server-Manifest, kein Layout |
| `support` | Rechte vergeben und entziehen, Einlöse-Codes erzeugen, Meldungen bearbeiten, Statistiken |
| `readonly` | `info`, `stats` |

   Den letzten `owner` kann man nicht entfernen.
6. **Begrenzung:** je Schlüssel und je Adresse (Referenz: 600 Anfragen je Minute, Kopplung 5 je Minute). Rumpf höchstens 64 KiB außer beim Hochladen von Dateien.

### Endpunkte

| Endpunkt | Rolle | Zweck |
| --- | --- | --- |
| `GET {admin}/hello` | – | Modul, `instance`, Server-ID, Zeit |
| `POST {admin}/pair` | Kopplungscode | Admin-Schlüssel registrieren |
| `GET {admin}/info` | alle | eigene Rolle, Versionen (`root`, `timestamp`, `snapshot`, `manifest`), Online-Schlüssel des Servers, Grenzen, Kopf des Prüfprotokolls |
| `POST {admin}/blobs/missing` | `owner`, `publisher` | `{"paths": [...]}` (höchstens 10.000) → `{"missing": [...]}` |
| `PUT {admin}/blobs/{pfad}` | `owner`, `publisher` | eine inhaltsadressierte Datei hochladen |
| `POST {admin}/publish` | `owner`, `publisher` | neuen Stand prüfen und atomar sichtbar machen; `dry_run` nur prüfen |
| `GET`/`POST {admin}/keys`, `DELETE {admin}/keys/{key_id}`, `POST {admin}/pairing-codes` | `owner` | Admin-Schlüssel und Kopplungscodes |
| `GET {admin}/audit?after={seq}&limit={n}` | `owner` | Prüfprotokoll |
| `GET {admin}/stats` | alle | Abrufe je Inhalt und Tag |
| `GET {admin}/entitlements/{sub}`, `PUT`/`DELETE {admin}/entitlements/{sub}/{item}` | `owner`, `support` | Rechte ansehen, vergeben, beenden (A8 „Ende eines Rechts“) |
| `POST {admin}/redeem-codes` | `owner`, `support` | Einlöse-Codes erzeugen. *(Änderung 2027-01-J)* Rumpf: `{"label", "count", "grants": {"items": [{"item", "grant"}]}, "max_redemptions", "holders": ["account"], "redeem_from", "redeem_until", "valid_until", "valid_for_days", "passphrase", "transferable"}`; die alte Form `{"item", "count"}` bleibt gültig. Die Antwort nennt die Codes genau einmal und die Kennung des Stapels |
| *(Änderung 2027-01-J)* `GET {admin}/redeem-codes` | `owner`, `support` | Stapel mit Kennung, `label`, Eigenschaften und Zählern (Einlösungen, pausierte und zurückgezogene Codes), nie die Codes |
| *(Änderung 2027-01-J)* `POST {admin}/redeem-codes/{id}/revoke` | `owner`, `support` | Stapel zurückziehen; mit `{"end_rights": true}` enden auch die damit vergebenen Rechte (`ended_reason: "revoked"`) |
| `POST {admin}/markets/acknowledge` *(Änderung 2027-01-I)* | `owner` | Bestätigung des Betreibers zu einem Hochrisiko-Land (`code`, `name`, `action: unlock/lock`, `profile_version`) ins Prüfprotokoll; die Freischaltung selbst steht in `markets.unlocked` des Server-Manifests |
| `GET {admin}/reports`, `POST {admin}/reports/{id}` | `owner`, `support` | Meldungen (A10) ansehen und bearbeiten |

### Hochladen

1. Hochgeladen werden nur **inhaltsadressierte** Dateien unter den festen Pfaden aus A3: `{pub}/<ordner>/<hex>.json` für `snapshot`, `snapshot-node`, `snapshot-delta`, `catalog`, `items`, `releases`, `manifests`, `layout`, `strings`, `search-index`, *(Änderung 2027-01-H)* `look`, dazu `{pub}/assets/<hex>` und `{chunks}/<hex>`. Der Server MUSS jeden anderen Pfad ablehnen (`400 invalid_path`), insbesondere `..`, kodierte oder versteckte Abschnitte, `fsip.json`, `timestamp.json` und `root/`.
2. Der Server MUSS prüfen, dass der SHA-256 der Bytes dem Namen entspricht (`422 hash_mismatch`), und Größen begrenzen (`413 too_large`; Referenz: Datenstück 64 MiB, Metadaten 8 MiB).
3. Weil jede Datei nach ihrem Hash heißt, ist Hochladen beliebig fortsetzbar und für Clients unsichtbar, solange kein Snapshot auf sie zeigt. `blobs/missing` nennt, was noch fehlt; das Werkzeug lädt nur das.

### Veröffentlichen

`POST {admin}/publish` mit `{"roots": ["<Base64 einer Root-Hülle>", …], "manifest": "<Base64 der Hülle von fsip.json>", "snapshot": "sha256:…", "timestamp": "<Base64>" | null, "dry_run": false}`.

1. **Prüfung wie ein Client:** Der Server MUSS den vorgeschlagenen Stand vollständig nach A4 prüfen: neue Root-Fassungen als lückenlose Kette ab der aktuellen (Schwelle der alten und der neuen Fassung), Server-Manifest mit Rolle `targets` und Origin, Timestamp, Snapshot-Baum mit Deltas, alle `targets`-Dateien (bei Delegation mit Herausgeber-Signatur), Release-Manifeste mit Teilen und alle Datenstücke (vorhanden, Hash). *(Änderung 2027-01-H)* Nennt der Snapshot `look/v1`, prüft der Server den Look wie ein Client nach A15 (Schema, Budgets, jede Datei mit Neuaufbau, Blitzprüfung, jede Variante); Fehler: `422 inconsistent` mit den Meldungen des Looks in `errors`. Hat der Server noch keine Root, legt die erste Veröffentlichung `root/1.json` und damit die Server-ID fest (nur Rolle `owner`).
2. **Keine Rückschritte:** `root`-Fassungen nur anhängen; `version` von Timestamp, Snapshot und Server-Manifest MUSS größer sein als die veröffentlichte (gleich nur bei identischer Datei); keine `targets`-Datei DARF im Snapshot eine kleinere `version` haben als bisher; `root/1.json` DARF sich nie ändern. Fremde Signaturen (Schlüssel nicht in der Root) sind ein Fehler. Das gilt auch für `owner` (`409 rollback` bzw. `422 invalid_signature`). Ein Rückschritt ist nur nach einem **Notfall-Befehl am Server selbst** zulässig (Referenz: `fsip-serverd admin allow-rollback --minutes 10 --reason …`), höchstens 60 Minuten, für eine Veröffentlichung, und wird im Prüfprotokoll vermerkt. Über `{admin}` lässt er sich nicht auslösen.
3. **Umfang der Rolle `publisher`:** Geänderte, neue oder entfernte logische Namen dürfen nur `items/<id>` und `releases/<id>` der eigenen Inhalte sein, dazu `catalog/*` und `search-index`, sofern sich darin nur Einträge der eigenen Inhalte ändern. Keine neue Root, Server-Manifest inhaltlich unverändert.
4. **Atomar:** Erst wenn alle Prüfungen bestanden sind, schreibt der Server in dieser Reihenfolge: neue `root/{n}.json`, `.well-known/fsip.json`, zuletzt `timestamp.json`. Die inhaltsadressierten Dateien liegen da schon. Bricht etwas vorher ab, bleibt der alte Stand sichtbar und gültig. Mehrere Instanzen veröffentlichen nie gleichzeitig (Sperre im gemeinsamen Zustand, sonst `409 publish_in_progress`).
5. **Timestamp:** Hat der Server einen eigenen Online-Schlüssel der Rolle `timestamp` (siehe unten), signiert er den Timestamp selbst und `timestamp` bleibt `null`. Sonst MUSS das Werkzeug einen signierten Timestamp mitschicken.
6. Die Antwort nennt die geprüften Versionen, die Zahl der Inhalte, Manifeste und Datenstücke, Warnungen und Fehler. `dry_run: true` prüft alles, schreibt nichts.

### Online-Rollen auf dem Server

Wie bei TUF üblich, sind `timestamp` und `snapshot` Online-Rollen (A4). Ein Server mit `admin@1` DARF einen eigenen Schlüssel für `timestamp` und KANN einen für `snapshot` halten; der Schlüssel entsteht auf dem Server und verlässt ihn nie, `GET {admin}/info` nennt den öffentlichen Teil. Gültig wird er erst, wenn der Betreiber ihn mit einer neuen Root-Fassung in die Rolle aufnimmt (neben dem eigenen Schlüssel, Schwelle 1). Dann

- erneuert der Server den Timestamp selbstständig vor Ablauf (Referenz: wenn weniger als die Hälfte der Gültigkeit übrig ist), ohne cron-Job beim Betreiber,
- und, falls er `snapshot` hält, eine Snapshot-Wurzel mit unveränderter Dateiliste und `version` + 1, bevor sie abläuft.
- *(Änderung 2027-01-J)* Ebenso erneuert er die **Zeiger der Bereiche** (`{realms}/members/pointer.json`, Art `realm-pointer`, und `{pub}/spaces/<id>/pointer.json`, Art `space-pointer`; beide Rolle `timestamp`), bevor sie ablaufen (Referenz: wenn weniger als die Hälfte der bisherigen Gültigkeit `expires` − `server_time` übrig ist). Er DARF dabei nur einen Zeiger neu signieren, der mit der Rolle `timestamp` der geltenden Root signiert ist, und MUSS dessen Inhalt unverändert lassen (`realm` bzw. `space`, `snapshot` mit `hash`, `version` und `sealed`, `epoch`); nur `expires` und `server_time` ändern sich, `expires` MUSS später sein als bisher und höchstens 400 Tage nach `server_time` liegen. Die Version eines Bereichs bleibt dabei gleich und sinkt nie. Den Zeiger von `members` DARF er nicht über den Ablauf der Wurzel des Bereichs hinaus verlängern. Bereichs-Wurzeln, Link-Dateien und Inhalte signiert oder versiegelt er nie; die Wurzel eines Zugangsbereichs kann er nicht lesen. Deshalb SOLL das Werkzeug Bereichs-Wurzeln deutlich länger gültig machen als ihre Zeiger (Referenz: Wurzel 365 Tage, Zeiger wie der Snapshot); die Frische sichert der kurzlebige Zeiger, wie der Timestamp beim öffentlichen Snapshot. `GET {admin}/info` nennt `renews_areas: true`, wenn der Server so erneuert; sonst SOLL das Werkzeug vor dem Ablauf der Zeiger warnen („Areas expire on … – publish again or enable automatic renewal“).

Ein gestohlener Online-Schlüssel erlaubt nur, einen gültigen Stand länger auszuliefern oder einzufrieren, nie fremde Inhalte (die signiert `targets`); *(Änderung 2027-01-J)* das gilt auch für die Zeiger der Bereiche, deren Wurzeln `snapshot` signiert. Das Werkzeug MUSS vor dem Veröffentlichen die aktuellen Versionen von Timestamp und Snapshot beim Server erfragen und darüber hinaus zählen.

### Prüfprotokoll

1. Der Server MUSS jede Anfrage unter `{admin}` außer `hello` protokollieren: `seq`, `time`, `key_id` (oder `pairing`), `role`, `action`, `target`, `result` (`ok`, `denied`, `failed`), `detail`, Adresse.
2. Einträge sind verkettet: `hash = SHA-256("fsip-audit-v1\n" + prev + "\n" + JCS(Eintrag ohne hash))` mit `prev` = `hash` des vorigen Eintrags (beim ersten 64 Nullen), Hex. `info` nennt `audit_head` (`seq`, `hash`); ein Werkzeug SOLL den zuletzt gesehenen Kopf speichern und eine Kette, die ihn nicht mehr enthält, als Manipulation melden.

### Statistik

`GET {admin}/stats` liefert `{"items": {"<id>": {"total": n, "days": {"2027-01-05": n}}}}`: abgerufene Release-Manifeste je Inhalt und Tag. Der Server DARF dafür keine personenbezogenen Daten speichern (keine Adressen, keine Konten).

## A15 Gestaltung von Stores (`look@1`) *(Änderung 2027-01-H)*

`look@1` ist ein optionales Profil, mit dem ein Store Farben, Flächen, Formen, Schrift, Kacheln, Medien, Bewegung und den Aufbau seiner Seiten bestimmt. Der Store **beschreibt** Aussehen mit Daten aus festen Listen; der Client **zeichnet**. Es gibt keinen Weg, auf dem Code, Markup oder CSS-Text des Stores in den Client gelangt. Ein Store MUSS ohne Look vollständig benutzbar sein; ein Client ohne `look@1` zeigt den Standard (A6 „Gestaltung“).

### Begriffe

- **Rahmen:** alles, was der Client in eigenen Farben zeichnet: Seitenleiste, Rahmenleiste (Name des Stores aus dem Manifest, Fingerabdruck der Server-ID, Vertrauenssymbol, „Bewegung pausieren“, *(2027-01-J1)* Konto-Chip, Menü des Stores), Rechtszeile, Dialoge, Menüs, Toasts, Tooltips. Kontoangaben erscheinen nur im Rahmen; wo der Client ein Konto anzeigt, nennt er zugleich den Namen des Stores und den Host von `auth.issuer` aus dem geprüften Manifest und lädt für die Anzeige keine Adresse außerhalb von `{me}`.
- **Bühne:** der Bereich unter der Rahmenleiste, in dem der Look wirkt. Hart beschnitten, eigener Stapelkontext.
- **Schutzelement:** Bedienelement oder Pflichtangabe des Clients auf der Bühne (Hauptknopf mit Preis und Fortschritt, „…“-Menü, Preis, Rabatt, Steuerhinweis, Altersplakette, Metadatenleiste, Angebots- und Rechtskasten, Hinweise des Clients, Tabs, Pause-Knopf am Video). Es steht auf einer **Schutzplatte**, deren Farbe der Client berechnet. *(Änderung 2027-01-K2)* Der Look gestaltet Schutzelemente nur über `buttons` und nur die dort genannten Knöpfe; alles andere an ihnen bleibt Aussehen des Clients.
- **Aufgelöster Look:** das Ergebnis der Prüfung im Kern: nur geprüfte Werte (Farben als `#rrggbb` je Schema, Kontrastentscheidungen, Platten, Bewegungen als Keyframes), die die Oberfläche ohne weitere Auswertung abbildet.

### Dokument und Abruf

- DSSE-Hülle mit payloadType `application/vnd.fsip.look+json`, Rolle `targets`. Logischer Name im Snapshot `look/v1`, Abruf `GET {pub}/look/{hash}.json` (in `realms@1` unter `{realms}/members/look/`; ein Bereich KANN einen eigenen Look haben, sonst gilt der öffentliche).
- Höchstens 256 KiB, Tiefe höchstens 12, UTF-8 ohne BOM; doppelte Schlüssel sind ein Fehler.
- Der Server nennt `look` (Fassung 1) nur unter `profiles`, nie unter `requires`.
- Oberste Ebene: `look` (MUSS, ganze Zahl 1), `schemes` (MUSS: `["light"]`, `["dark"]` oder beide), `name`, `assets`, `palette`, `type`, `shape`, `density`, `surfaces`, `tiles`, `styles`, `motions`, `product`, *(2027-01-K2)* `buttons`, `motion_level`, `variants`. Jedes Feld außer `look` und `schemes` KANN fehlen; es gilt der Standard des Clients. Unbekannte Felder ignoriert der Client (Hinweis `look.unknown`).
- Hat `schemes` einen Eintrag, zeigt die Bühne immer dieses Schema; der Rahmen bleibt im Schema des Nutzers.

### Bausteine des Aussehens (Kurzfassung)

| Teil | Inhalt | Grenzen |
| --- | --- | --- |
| `assets` | Dateitabelle: Schlüssel `^[a-z][a-z0-9_]{0,31}$` → `hash`, `kind` (`image`, `pattern`, `vector`, `video`, `anim`, `font`), `mime`, `bytes`, bei Rastern `w`/`h`, bei Video `ms`, `fps`, `poster`, `renditions`, bei Bildern `alt` oder `decorative` | 64 Einträge; der Look verweist nur über Schlüssel auf Dateien, Hashes oder Adressen an anderer Stelle sind ein Fehler |
| `palette` | Rollen `bg`, `surface`, `surface_2`, `text`, `text_muted`, `line`, `accent`, `accent_2`, `c1`…`c8`, je Schema (`light`/`dark`); nur `#rrggbb` (alles CSS-Ähnliche: `look.css_like`) | – |
| `surfaces` | `page`, `masthead`, `section`, `hero`, `tile`, `panel`, `product_header`, `footer`: Füllungen (Farbe, linearer/radialer/konischer Verlauf, Muster, Bild, *(2027-01-K2)* Neun-Teile-Bild `slice`), Radius, Rand, Schatten, Glanz, Glas, Kantenform, Innenabstand | 4 Füllungen, 8 Stopps je Verlauf, 4 Schatten, 1 Neun-Teile-Bild; Ebenen nur in `page`, `masthead`, `hero`, `product_header`, `footer` |
| `layers` | `image`, `pattern`, `vector`, `anim`, `video` (nur `masthead`, `hero`, `product_header`, unterste Ebene), `fill`, `fx`, `text_deco`; Lage über `anchor`, `offset`, `size`, `rotate`, `opacity`, `mask`, `blend`, `bleed`, `narrow`; `z`: `back` oder `front` (nur Effekte) | 6 je Fläche, 4 für die Bühne |
| `type` | Rollen `display`, `heading`, `text` mit Schrift aus `fonts@1` (Anhang) oder Asset `font`, Gewicht, Laufweite, Stil; `scale`, `features`. Bedienelemente behalten immer die Schrift des Clients | 4 eigene Schriften, je 400 KiB |
| `shape` | Radien `s`/`m`/`l`/`xl`, Masken aus fester Liste (`rect`, `round`, `pill`, `circle`, `squircle`, `hex`, `octagon`, `diamond`, `ticket`, `arch`, `tab`, `slant_l`, `slant_r`, `notch`, `blob_1`…`blob_4`, `star`, `heart`) oder Pfad aus `M/L/C/Q/Z` in Einheitskoordinaten | Pfad: 64 Segmente, 4 Teilpfade |
| `tiles` | Kachel-Stile: Form (`row`, `card`, `cover`, `capsule`, `banner`, `icon_grid`, `list`, `ticket`, `polaroid`, `frame`), Seitenverhältnis, Maske, Fläche, Antwort auf Zeiger (`tint`, `lift`, `zoom_art`, `tilt`, `glow`, `reveal`, `sheen`) | 8 |
| `styles` | benannte Stile für Layout-Bausteine (`surface`, `layers`, Titel, Kachel-Stil, `scheme`, `accent`, Bewegung) | 48 |
| `motions` | eigene Keyframe-Bewegungen (Eigenschaften `x`, `y`, `scale`, `rotate`, `skew_*`, `tilt_*`, `opacity`, `blur`, `brightness`, `saturate`, `tint_alpha`, `glow`, `reveal`, `draw` …, je mit festem Wertebereich; Dauer, Verzögerung, Kurve inkl. Feder, Wiederholung, Richtung, Schritte) und vorgefertigte (`fade`, `rise`, `drop`, `slide_l`, `slide_r`, `zoom_in`, `zoom_out`, `pop`, `blur_in`, `wipe_l`, `wipe_r`, `iris`, `float`, `sway`, `spin_slow`, `breathe`, `lift`, `tilt`, `glow`, `sheen`, `zoom_art`); Auslöser `enter`, `in_view`, `scroll`, `hover`, `press`, `loop`, `pointer` | 32 Bewegungen, 12 Keyframes |
| `product` | Gestaltung der Produktseite: Kopf (`product_header`), Anordnung (`arrange`), Höhe | Titel, Hauptknopf mit Preis und Altersplakette MÜSSEN bei 900 × 560 ohne Rollen sichtbar sein |
| `buttons` | *(2027-01-K2)* Knopf-Stile `primary` (Hauptknopf), `secondary` („…“ und Nebenaktionen des Clients auf der Bühne), `link` (Verweise und Chips aus dem Layout): Füllungen, Form, Rand, Schatten, Leuchten, Schriftfarbe, Schreibung, Laufweite, Innenabstand, Mindesthöhe, Bewegung beim Drücken; Zustände `hover`, `press`, `disabled`, `busy` | 3 Stile; Mindesthöhe 32…64 px |
| `variants` | zeitgesteuerte Varianten (Saison-Looks): `from`/`until` (UTC oder Ortszeit), Änderungen als JSON Merge Patch auf den Grund-Look | 8 Varianten, höchstens 400 Tage; eine ungültige Variante macht den ganzen Look ungültig |

### Neun-Teile-Bilder und Knöpfe *(Änderung 2027-01-K2)*

**Neun-Teile-Bild** (Füllung in `fills` jeder Fläche, jedes Kachel-Stils, jedes Stils und jedes Knopfs, auch in Ebenen `fill`):

```json
{"slice": "frame", "insets": [8, 8, 8, 8], "width": [12, 12, 12, 12], "center": "fill",
 "repeat": "stretch", "scale": 2, "pixelated": true, "alpha": 1}
```

| Feld | Werte | Bedeutung |
| --- | --- | --- |
| `slice` | Schlüssel eines Assets `image` oder `pattern` | Andere Arten (`vector`, `anim`, `video`, `font`): Fehler `look.schema` |
| `insets` | 4 ganze Zahlen 0…256 (oben, rechts, unten, links), Pixel des Bilds | Ecken bleiben, Kanten und Mitte dehnen oder kacheln sich. Oben + unten MUSS kleiner als die Höhe sein, links + rechts kleiner als die Breite; alle 0 ist ein Fehler (`look.slice`) |
| `width` | 4 Zahlen 0…64 px | Gezeichnete Breite der Ränder vor `scale`; Standard `insets` |
| `center` | `fill` (Standard), `none` | Mitte zeichnen oder frei lassen |
| `repeat` | `stretch` (Standard), `repeat`, `round`, `space` | Kanten und Mitte dehnen oder kacheln |
| `scale` | 0,5…4 (Standard 1) | Faktor für die gezeichneten Ränder; außerhalb beschnitten |
| `pixelated` | `true`/`false` | Ohne Glättung vergrößern (Pixelgrafik) |
| `alpha` | 0…1 | Deckkraft |

Das Bild hat höchstens 1 024 px Kante. Gezeichnet ist jeder Rand höchstens 96 px breit, in Knöpfen 24 px; größere Werte verkleinert der Prüfer gleichmäßig (`look.clamped`). Je Füllungsliste höchstens ein Neun-Teile-Bild. Für den Kontrast zählt nur die Mitte (Leuchtdichte und Deckkraft der Pixel innerhalb der Ränder); ohne Mitte oder bei durchscheinenden Pixeln zusätzlich der Untergrund. Ob die Schutzplatten unsichtbar sein dürfen (Nr. 3), entscheidet ebenfalls die Mitte. Der Client zeichnet es wie CSS `border-image` aus der vom Kern neu kodierten Datei.

**Knöpfe** (`buttons.primary`, `buttons.secondary`, `buttons.link`):

```json
"buttons": {
  "primary": {"fills": [{"gradient": "linear", "angle": 180, "stops": [...]}], "radius": "m",
              "mask": "hex", "border": {"color": "#ffffff", "width": 1, "alpha": 0.2},
              "shadow": "lift", "glow": {"color": "accent", "size": 12, "alpha": 0.4},
              "text": "auto", "case": "upper", "tracking": 0.06, "padding": 22, "min_height": 44,
              "motion": "sink",
              "hover": {"glow": {"color": "accent", "size": 18, "alpha": 0.6}},
              "press": {"fills": [...]}, "disabled": {...}, "busy": {...}}
}
```

- Felder: `fills` (1…4; Farbe, Verläufe, Neun-Teile-Bild; Bild und Muster sind ein Fehler), `radius` (`s`, `m`, `l`, `xl`, `pill`, `none`), `mask` (`rect`, `round`, `pill`, `squircle`, `hex`, `octagon`, `slant_l`, `slant_r`, `notch`, `ticket`; Standard `pill`, mit `radius` `round`), `border`, `shadow` (Name aus `shape.shadows` oder `none`), `glow` (`color`, `size` 0…24 px, `alpha` 0…0,8), `text` (Rolle, `#rrggbb` oder `auto`), `case` (`none`, `upper`, `small_caps`), `tracking` (−0,02…0,2 em), `padding` (8…40 px waagrecht), `min_height` (32…64 px; kleinere Werte: 32, `look.clamped`), `motion` (`none`, `sink`, `squish`, `pop`). Zustände `hover` (auch Tastaturfokus), `press`, `disabled`, `busy` tragen `fills`, `border`, `shadow`, `glow`, `text`; Fehlendes gilt aus dem Ruhezustand.
- Fehlt ein Stil, zeichnet der Client diesen Knopf wie bisher. Ohne `fills` ist `primary` in der Akzentfarbe gefüllt, `secondary` und `link` sind durchsichtig.
- Der Look beschreibt nur die Fläche. Beschriftung, Preis, Symbol, Fortschritt, Warte- und Pausenanzeige zeichnet der Client mit seiner Schrift; es gibt kein Feld für Text, Bild oder Ziertext im Knopf (solche Felder: `look.unknown`). Die Trefferfläche ist mindestens 32 px hoch.
- Kontrast: Die Schrift jedes Zustands MUSS 4,5:1 gegen die Fläche des Knopfs erreichen; der Prüfer korrigiert nach der Korrekturleiter (Nr. 4), als letzte Stufe mit einer Platte hinter der Beschriftung (`look.contrast_fixed`, Pfad `/buttons/…`). Der Untergrund ist für `primary` und `secondary` jede Schutzplatte des Schemas, für `link` die Seite. `primary` und `secondary` MÜSSEN sich 3:1 von jeder Schutzplatte abheben (bei Neun-Teile-Bildern der dunkelste oder hellste Teil, sonst jeder Teil der Fläche) oder einen Rand mit mindestens 1 px, Deckkraft 0,9 und 3:1 tragen; sonst zeichnet der Client einen Ring von 2 px in der Textfarbe der Platte und statt einer Form mit Ecken `round`.
- Beschäftigt: Der Client legt seinen Fortschrittsbalken über `busy`, in einer Farbe, die der Prüfer aus dem Akzent mit 3:1 gegen `busy` bestimmt (Schrift darauf 4,5:1). Nicht verfügbar: Der Client dämpft `disabled` zusätzlich (Deckkraft, Sättigung); ein beschäftigter oder nicht verfügbarer Knopf bleibt so immer vom Ruhezustand unterscheidbar.
- `motion` wirkt nur bei Bewegungsstufe `full`; bei `reduced` und `off` und bei `prefers-reduced-motion` wechselt nur das Aussehen.
- Die Gestaltung gilt nicht für den Rahmen, Dialoge, Menüs, Bewertungen (A16) und den Angebots- und Rechtskasten.

### Pflichten des Clients

1. **Rahmen und Bühne:** Nichts aus dem Look wird außerhalb der Bühne gezeichnet. Der Rahmen ist deckend, in Client-Farben und -Schrift und steht immer (klebt oben). Vertrauens- und Sicherheitszustände erscheinen nur im Rahmen und in Dialogen. Gesperrte und gestörte Zustände (Locked, Not connected, Wartung, Fehler, leer) zeigt der Client ohne Look.
2. **Feste Schichtfolge** (von unten): Füllungen von `page`, Bühnen-Ebenen `back`, Füllungen des Bausteins, Ebenen des Bausteins `back`, **Inhalt**, Ebenen `front` (nur Effekte, Deckkraft ≤ 0,4), **Schutzelemente**, Rahmen, Dialoge. Es gibt kein Feld für eine Stapelzahl. Alle Ebenen haben keine Zeigerwirkung und sind für Hilfstechnik verborgen.
3. **Schutzplatten:** deckend oder mindestens 0,85 deckend in einer aus `bg`/`surface` abgeleiteten Farbe. Über ruhigen, einfarbigen Flächen mit ausreichendem Kontrast DARF die Platte unsichtbar sein; über Bildern, knappen Verläufen, Video und Effekten ist sie immer sichtbar. Die gefüllte Pille in Akzentfarbe ist dem Hauptknopf vorbehalten; er MUSS sich 3:1 von seiner Platte abheben.
4. **Kontrast** (WCAG 2.2): Text 4,5:1, großer Text 3:1, Bedienelemente 3:1. Der Client lehnt wegen Kontrast nie ab, er korrigiert in fester Reihenfolge: Helligkeit im selben Farbton verschieben → Schwarz/Weiß → Schleier (Schwarz bzw. Weiß ab 0,55 Deckkraft garantiert 4,5:1) → deckende Platte. Den Untergrund bestimmt er exakt für Farben und Verläufe, für Bilder über das 5./95. Perzentil der Leuchtdichte, für Video, animierte Bilder, Glas und Effekte über ihre Abdeckung (ungünstigster Fall, Anhang `fx@1`).
5. **Übersetzung ohne Freitext:** Aussehen wird nur über CSS-Variablen `--lk-*` am Bühnen-Element, Klassen und Datenattribute aus festen Listen und CSSOM-Zuweisungen mit Werten, die der Client aus Zahlen baut, gesetzt. Keine `style`-Elemente, kein `innerHTML`, keine Stil-Attribute im Markup; die CSP bleibt `style-src 'self'`, `script-src 'self'`. Zusätzlich nötig ist nur `media-src` für geprüfte Videos aus dem Kern (`blob:`). Texte des Stores gelangen nur als `textContent` und Alt-Text ins Dokument.
6. **Medien:** Der Kern lädt jede Datei mit harter Längengrenze (`bytes`), prüft Hash, Art und Grenzen, dekodiert Rasterbilder (PNG/APNG, WebP, JPEG) und baut sie neu auf (die WebView sieht nur neu kodierte Dateien). SVG wird nicht ausgeliefert; Vektoren stehen im eigenen Format `application/vnd.fsip.vector+json` (Pfade aus Zahlen, Füllung/Strich aus Rollen oder `#rrggbb`). Videos (WebM/VP9/AV1, MP4/H.264) werden über die Container-Metadaten geprüft: genau eine Videospur, keine Tonspur, keine Verschlüsselung, keine externen Verweise, keine Fragmente, höchstens 1920 × 1080, 30 Bilder/s, 20 s, 8 MiB je Fassung. Videos laufen stumm, ohne Steuerleiste, zeigen zuerst ihr Standbild, haben einen Pause-Knopf des Clients und spielen höchstens dreimal.
7. **Eigene Schriften:** Ein Client DARF eine Schrift aus dem Store nur verwenden, wenn er sie nach dem Dekodieren vollständig prüft und neu aufbaut (Tabellen, Glyphen innerhalb der erlaubten Box, keine Hinting-Programme). Kann er das nicht, MUSS er die Ersatzschrift aus `fonts@1` (`fallback`) verwenden (Hinweis `look.font.disabled`).
8. **Bewegung:** Stufen `full`, `reduced`, `off`; `prefers-reduced-motion` und Stromsparmodus ergeben `reduced`. Von selbst Laufendes hält nach 60 s ohne Eingabe und außerhalb des Bilds an; „Bewegung pausieren“ in der Rahmenleiste hält alles an. Budgets zur Laufzeit: 2 sichtbare Effekte (1 je Fläche), 16 laufende Animationen, 2 animierte Bilder, 1 Video, Effekte höchstens 30 Bilder/s; Überschreitung führt zum Weglassen, nie zu einem Fehler.
9. **Blitzschutz** (WCAG 2.3.1): Keyframe-Bewegungen mit mehr als 3 Hin-und-zurück-Wechseln je Sekunde in Deckkraft, Helligkeit, Leuchten oder großer Skalierung sind ein Fehler (`look.flash`); der Client lässt die Bewegung weg. Schleifen mit diesen Eigenschaften dauern mindestens 1 000 ms. Animierte Bilder und Videos prüft der Kern bzw. die Oberfläche auf mehr als 3 allgemeine oder rote Blitze je Sekunde (Raster 4 × 4, mehr als ein Viertel der Fläche, Änderung der Leuchtdichte ≥ 10 %); betroffene Dateien erscheinen nur als Standbild (`look.flash_blocked`).
10. **Abgleich:** Der Look wird im normalen Abgleich (A4) geladen, mit allen Dateien in fester Reihenfolge, unabhängig von Fenstergröße, Schema oder Bewegungsstufe (Ausnahmen: eine Video-Fassung je Video nach Plattform, Varianten nach Datum). Bis alles geprüft ist, zeigt der Client den bisherigen Look oder den Standard; es gibt keinen halb geladenen Zustand. Der aufgelöste Look wird je (Hash des Looks, Fassung des Prüfers) gespeichert.
11. **Abschaltung:** Nutzer-Einstellungen „Use store designs“ (On / Colours only / Off), „Motion in stores“ (Full / Reduced / Off), „Play videos in stores“, „Use fonts from stores“ und je Store „Use this store's design“. Ist der Look aus, lädt der Client weder Look noch Dateien. Automatisch aus bei Zustand Locked, erzwungenen Farben oder hohem Kontrast des Systems, abgelehntem Look.
12. **Fallback:** Schema- oder Budgetfehler oder eine ungültige Variante → ganzer Look abgelehnt, Standard, Menü des Stores nennt den Code. Eine einzelne kaputte Datei → nur ihre Verwendungen entfallen. Unbekannter Effekt → `fallback` oder die Ebene entfällt. Unbekannte Felder → ignoriert.

### Budgets (Fehler im Dokument)

| Budget | Grenze |
| --- | --- |
| Dokument | 256 KiB, Tiefe 12 |
| Dateien ohne Video, alle Varianten | 16 MiB, 64 Einträge, 96 Megapixel dekodiert |
| Einzelbild / Muster / animiertes Bild | 3840 px Kante und 8,3 Megapixel, 1,5 MiB / 16…1024 px, 256 KiB / 1024 px, 150 Bilder, 10 s, 2 MiB, mindestens 40 ms je Bild |
| Video | 8 MiB je Fassung, 2 je Look (mit Varianten 4) |
| Vektor | 256 KiB, 256 Pfade, 8 000 Segmente |
| Schriften | 4 Dateien, 400 KiB je Datei |
| Stile / Kachel-Stile / Bewegungen / Schatten / Varianten | 48 / 8 / 32 / 4 / 8 |
| Neun-Teile-Bild *(2027-01-K2)* | Bild 1 024 px Kante; Ränder ganze Pixel 0…256, oben + unten < Höhe, links + rechts < Breite; gezeichnet 96 px je Rand (Knöpfe 24 px); `scale` 0,5…4; 1 je Füllungsliste |
| Knöpfe *(2027-01-K2)* | 3 Stile; Mindesthöhe 32…64 px, Innenabstand 8…40 px, Leuchten 24 px |

### Meldungen

Gemeinsamer Katalog für Client, Werkzeuge und Server; jede Meldung nennt Code, Art (Fehler, Hinweis), JSON Pointer und einen Text mit dem, was ist, und dem, was zu tun ist: `look.json`, `look.version`, `look.schema`, `look.css_like`, `look.asset.ref`, `look.asset.missing`, `look.asset.mismatch`, `look.asset.format`, `look.asset.broken`, `look.asset.limit`, `look.budget.bytes`, `look.budget.pixels`, `look.budget.count`, `look.budget.layers`, `look.font.rejected`, `look.font.disabled`, `look.font.fallback`, `look.video.audio`, `look.video.format`, `look.flash`, `look.flash_blocked`, `look.contrast_fixed`, `look.motion.clamped`, `look.clamped`, `look.unknown`, `look.fx.unknown`, `look.alt_missing`, `look.variant.expired`, *(2027-01-K2)* `look.slice` (Ränder eines Neun-Teile-Bilds passen nicht zum Bild, Bild zu groß, zwei Neun-Teile-Bilder in einer Füllungsliste). Werkzeuge DÜRFEN strenger prüfen als der Client, nie lockerer.

### Prüfung vor der Veröffentlichung

CLI, Studio und Server verwenden denselben Prüfer wie der Referenz-Client (`fsip-look`, Fassung des Prüfers im aufgelösten Look). `fsip publish` prüft den Look immer; Fehler verhindern die Veröffentlichung, `--look off` veröffentlicht ohne Look. `POST {admin}/publish` prüft den Look „wie ein Client“ mit allen Dateien und Varianten (A14); Fehler: `422 inconsistent` mit den Meldungen in `errors`. Ein statischer Server ohne `admin@1` kann nicht prüfen; dort schützt allein der Client.

### Anhang `fx@1`: Effekt-Bibliothek

| Gruppe | Namen | `front` erlaubt |
| --- | --- | --- |
| Niederschlag | `snow`, `rain`, `petals`, `leaves`, `confetti` (nur bei `enter`, höchstens 3 s), `embers`, `bubbles`, `dust` | ja |
| Himmel | `stars`, `starfield`, `aurora`, `clouds`, `fog`, `fireflies`, `particles_soft` | nein |
| Licht | `light_rays`, `bokeh`, `spotlight`, `glints`, `vignette` (steht, dunkelt nur ab) | nur `vignette` |
| Fläche | `waves`, `ripples`, `flow`, `mesh_gradient`, `caustics` | nein |
| Material | `grain`, `paper`, `scanlines`, `halftone`, `noise` | ja |
| Muster | `grid_floor`, `dots`, `lines`, `topography`, `circuit` | nein |

Gemeinsame Parameter: `alpha` 0…1, `seed` (ganze Zahl), `z` (`back`/`front`), `fallback` (Name aus `fx@1` oder `none`); dazu je Effekt `density`, `speed`, `size`, `wind`, `colors` (bis 3, `#rrggbb` oder Rolle), `angle`, `spread`, `intensity`, `scale`, `amplitude`, `height`, `perspective`, `animate`. Werte außerhalb des Bereichs werden beschnitten, unbekannte Parameter ignoriert. Bei `reduced` zeigt der Client ein Standbild mit gleicher Saat, bei `off` nichts außer `grain`, `paper`, `vignette`, `halftone`, `dots`, `lines`. Ein Client DARF nur einen Teil der Bibliothek zeichnen; für die übrigen Namen gilt `fallback`. Für die Kontrastberechnung legt jeder Effekt eine Abdeckung fest (Anteil und Helligkeit der gezeichneten Teilchen), mit der der Prüfer den ungünstigsten Untergrund bestimmt.

### Anhang `fonts@1`: Schrift-Bibliothek

Namen, die jeder Client mit `look@1` kennt (Art in Klammern): `inter`, `atkinson_next`, `space_grotesk`, `bricolage`, `archivo` (Sans); `source_serif`, `fraunces`, `playfair`, `lora` (Serif); `anton`, `bebas_neue`, `oswald`, `dm_serif_display`, `cinzel` (Plakat); `nunito`, `baloo` (rund); `jetbrains_mono`, `atkinson_mono`, `orbitron` (Mono); `pixelify`, `press_start`, `silkscreen` (Pixel); `caveat` (Hand); `noto_sans`, `noto_serif` (Weltschrift). Alle unter der SIL Open Font License. Ein Client DARF nur einen Teil mitliefern; für die übrigen Namen nimmt er eine mitgelieferte Schrift derselben Art. Der Store kann keine Schrift über einen Namen laden, den der Client nicht kennt.

## A16 Rückmeldungen von Nutzern (`feedback@1`) *(Änderung 2027-01-J)*

**Stufe 1:** Bewertungen ohne Text. *(Änderung 2027-01-J3)* **Stufe 2** (Abschnitt „Texte von Nutzern“ unten): Rezensionstext, Kommentare unter Beiträgen, Antworten, „Hilfreich“, Moderation mit Begründungen und Beschwerden. Ein Client, der Stufe 2 nicht kennt, zeigt bei einem Block mit Stufe-2-Feldern nur die Bewertungen.

**Grundsätze**

1. `feedback@1` ist freiwillig. Der Server nennt es nur unter `profiles`, nie unter `requires`. Kein anderer Teil von FSIP DARF davon abhängen.
2. Bewertungen sind Angaben Dritter, die der Store sammelt. Sie sind nicht signiert und gehören nicht zur Vertrauenskette. Ein Client DARF aus ihnen weder ein Badge (B1) noch eine Sicherheitsaussage ableiten und DARF sie nicht über Server hinweg vergleichen, sortieren oder zusammenführen.
3. Schreiben setzt eine Anmeldung voraus. Lesen unter `{pub}` ist anonym; der Client sendet dort nie ein Token.

**Erklärung im Server-Manifest**

```json
"feedback": {
  "rating": {"scale": "stars",
             "labels": {"1": {"en": "Poor"}, "5": {"en": "Excellent"}}},
  "who": "owners",
  "verification": {"method": "owners", "info_url": "https://store.example.org/reviews"},
  "rules_url": "https://store.example.org/community-rules"
}
```

| Feld | Werte | Bedeutung |
| --- | --- | --- |
| `rating.scale` | `binary`, `stars`, `points` | Fehlt `rating`, gibt es keine Bewertung |
| `rating.decimals` | `0` (Standard) oder `1` | Nur bei `points`: ganze Punkte oder Zehntel |
| `rating.labels` | Sprachobjekte | `binary`: Schlüssel `up`, `down`. `stars`: `1` bis `5`. `points`: `min`, `max`. Je höchstens 24 Zeichen |
| `who` | `accounts` (Standard), `owners` | `owners`: nur Konten mit aktivem oder früherem Recht am Inhalt |
| `read` | `public` (Standard), `login` | Reserviert; Stufe 1 liest immer unter `{pub}` |
| `min_age` | Zahl | Mindestalter laut Store. Nur Anzeige; durchsetzen MUSS der Server |
| `verification.method` | `owners`, `accounts`, `none` | Wie der Store sicherstellt, dass Bewertungen von Nutzern des Inhalts stammen. MUSS angegeben sein, wenn `rating` aktiv ist |
| `rules_url`, `verification.info_url` | `https` | Regeln und Erklärung des Stores. SOLL vorhanden sein |
| `review_text` | `none` (Standard), `optional`, `required` | Stufe 2: Text zur Bewertung; braucht `rating` |
| `post_comments` | `true`/`false` | Stufe 2: Kommentare unter News-Beiträgen |
| `replies` | `none`, `publisher`, `all` | Stufe 2: Antworten. `publisher` (Standard, sobald es Texte gibt): nur der Store. `all` nur nach ausdrücklicher Aktivierung im Werkzeug des Betreibers |
| `helpful` | `true`/`false` | Stufe 2: „Hilfreich“ an Rezensionen |
| `moderation` | `post` (Standard), `pre` | `pre`: neue Texte erscheinen erst nach Freigabe |
| `max_chars` | `{"review", "comment", "title"}` | Höchstens 4 000 / 2 000 / 120 Zeichen |
| `sorts` | `helpful`, `newest`, `oldest`, `rating_high`, `rating_low` | Erster Wert ist der Standard; `helpful` nur mit `helpful: true` |

Produktseite und Beitrag KÖNNEN `feedback: false` tragen. Sie können nichts einschalten, was das Manifest nicht erklärt.

**Skalen**

| Skala | `value` (ganze Zahl) | Zusammenfassung | Anzeige des Clients |
| --- | --- | --- | --- |
| `binary` | `1` (dafür), `0` (dagegen) | `{"item", "count", "up"}` (`up`: Zahl der Stimmen dafür) | Anteil in Prozent und Zahl, Daumen-Symbole des Clients |
| `stars` | `1` bis `5` | `{"item", "count", "mean": "4.3", "dist": [n1 … n5]}` | Mittel mit einer Nachkommastelle, Sterne, Verteilung |
| `points`, `decimals: 0` | `0` bis `10` | `{"item", "count", "mean": "8.4", "dist": [11 Werte]}` | „8.4 / 10“ |
| `points`, `decimals: 1` | `0` bis `100` (Zehntel) | wie oben, `dist` nach ganzen Punkten | „8.4 / 10“ |

`mean` ist ein Dezimal-String. Bei weniger als drei Stimmen lässt der Server `mean`, `up` und `dist` weg; der Client zeigt dann nur die Zahl der Bewertungen. Symbole und Zahlen zeichnet immer der Client; `labels` stehen daneben und ersetzen sie nie. Wechselt ein Store die Skala, MUSS er alte Werte selbst umrechnen oder verwerfen.

**Endpunkte (Stufe 1)**

| Endpunkt | Zweck |
| --- | --- |
| `GET {pub}/feedback/summary?items=<id>,<id>` | `{"scale", "summaries": [Zusammenfassung …]}` für höchstens 50 Inhalte; `Cache-Control: public` |
| `GET {me}/feedback/items/{item}/mine` | Eigene Bewertung `{"rating": {"value"}, "updated_at"}` oder 404 |
| `PUT {me}/feedback/items/{item}/mine` | Eigene Bewertung setzen: `{"rating": {"value": 4}}` (JSON, höchstens 1 KiB, `Idempotency-Key`) |
| `DELETE {me}/feedback/items/{item}/mine` | Eigene Bewertung löschen |
| `POST {me}/feedback/erase` | Alle eigenen Bewertungen bei diesem Server löschen |

**Pflichten des Servers**

1. Jeden Schreibzugriff nach D2 prüfen; `who` durchsetzen (sonst 403 `forbidden`), Werte gegen die Skala prüfen (400 `invalid_request`).
2. Je Konto und je Adresse begrenzen und mit 429 und `Retry-After` antworten.
3. Bewertungen nicht mit dem `sub` speichern, sondern unter einem Schlüssel, der sich ohne Geheimnis des Servers nicht auf das Konto zurückführen lässt; eigene Bewertungen auf Wunsch löschen (`DELETE`, `erase`) und beim Löschen des Kontos entfernen.
4. In der Zusammenfassung keine einzelnen Bewertungen und keine Konten nennen.

**Pflichten des Clients**

1. Der Bereich „Ratings“ ist ein Schutzelement nach A15: Aussehen des Clients, auf einer Schutzplatte, mit einer vom Client gesetzten Überschrift und der Herkunftszeile („Collected by <host>“). Der Look hat darauf keinen Einfluss außer dem Platz in der Seite.
2. Für Stores im Alarmzustand lädt er nichts aus dem Modul. Für Stores mit unbestätigter Server-ID lädt er erst nach einer Handlung des Nutzers.
3. Er MUSS Bewertungen insgesamt abschaltbar machen (Einstellung und Policy).
4. Fremde Daten aus dem Modul speichert er nicht dauerhaft; die eigene Bewertung behandelt er wie Kontodaten (C2 Nr. 13).
5. Texte von Nutzern gelangen nur als Textknoten ins Dokument, Adressen darin werden nie zu Links, Avatare anderer Nutzer gibt es nicht.

### Texte von Nutzern (Stufe 2) *(Änderung 2027-01-J3)*

**Endpunkte**

| Endpunkt | Zweck |
| --- | --- |
| `GET {pub}/feedback/items/{item}/entries?sort=&cursor=` | Rezensionen eines öffentlichen Inhalts (`EntryList`), anonym; Inhalte aus `members` oder Zugangsbereichen dort nie |
| `GET {pub}/feedback/posts/{feed}/{post}/entries` | Kommentare unter einem Beitrag |
| `GET {pub}/feedback/entries/{id}/replies` | Antworten |
| `PUT {me}/feedback/items/{item}/mine` | wie Stufe 1, dazu `title`, `text`, `lang` (Rumpf höchstens 16 KiB) |
| `POST {me}/feedback/posts/{feed}/{post}/entries`, `POST {me}/feedback/entries/{id}/replies` | Kommentar, Antwort (`replies: all`) |
| `PUT`/`DELETE {me}/feedback/entries/{id}/helpful` | „Hilfreich“ |
| `PUT`/`DELETE {me}/feedback/entries/{id}`, `GET {me}/feedback/mine` | Eigenen Text ändern, löschen; eigene Texte mit Zustand |
| `GET {me}/feedback/profile` | Öffentlicher Name des Kontos bei diesem Store (vom Server vergeben, z. B. `Player-7Q2K`) |
| `GET {me}/feedback/decisions`, `POST {me}/feedback/decisions/{id}/appeal` | Entscheidungen zu eigenen Texten und Meldungen, Beschwerde |

Ein Eintrag (`Entry`) trägt `id`, `kind` (`review`, `comment`, `reply`), `author` (`{id, name, role}`; `role: store` nur für Antworten des Stores), `owner`, `rating`, `title`, `text`, `lang`, `created_at`, `edited_at`, `helpful`, `replies` (`{count, first}`), `state` (nur für den Autor und `admin@1`).

**Pflichten des Servers**

1. Texte vor dem Speichern bereinigen: Steuerzeichen, Richtungs- und Isolationszeichen (U+202A–U+202E, U+2066–U+2069), unsichtbare Formatzeichen entfernen, NFC, Länge nach `max_chars`.
2. Namen vergibt der Server; ein Konto kann keinen Namen wählen, der wie der Store, „FSIP“ oder ein Rollenname aussieht. `role: store` setzt nur `admin@1`.
3. Begrenzen: je Konto und Stunde höchstens 5 Rezensionen, 20 Kommentare, 120 „Hilfreich“; derselbe Text innerhalb kurzer Zeit wird abgelehnt (429 bzw. 409). Keine Captchas.
4. Jede Maßnahme (`removed`, `visibility_restricted`, `edit_required`, `posting_suspended`, `account_restricted`) braucht eine Begründung mit `ground` (`illegal`, `terms`), `reference`, `facts`, `source` (`notice`, `own_initiative`) und Angabe zu automatisierter Erkennung; der Autor erfährt sie über `notices@1` und kann Beschwerde einlegen.
5. Meldungen (A10) nennen ein Ziel `{"type": "item"|"post"|"entry", …}`; der Melder erfährt die Entscheidung (`report.decision`).

**Pflichten des Clients**

1. Texte nur als Text, `dir="auto"`, mit „Read more“ ab einer festen Länge; keine Links, keine Bilder, keine Formatierung.
2. Statt Avataren ein Muster, das der Client aus der pseudonymen Autor-ID zeichnet. Antworten des Stores trägt der Client mit eigenem Symbol und dem Namen aus dem geprüften Manifest – nie mit einem Namen aus dem Eintrag.
3. „Melden…“ an jedem Text, „Diese Person ausblenden“ nur lokal, „Text kopieren“.
4. Werkzeuge des Betreibers schalten Texte erst ein, nachdem der Betreiber eine Pflichten-Checkliste bestätigt hat (`POST {admin}/feedback/duties`, steht im Prüfprotokoll).

### Hinweise an Konten (`notices@1`) *(Änderung 2027-01-J3)*

`GET {me}/notices?cursor=` liefert `{"notices": [{"id", "type", "created_at", "target"}], "cursor"}`. Typen: `feedback.reply`, `feedback.publisher_reply`, `feedback.decision`, `report.decision`, `order.changed`, `order.withdrawal_received`, `subscription.renewal_upcoming`, `subscription.canceled`, `entitlement.granted`, `entitlement.ending`, `entitlement.ended`. Unbekannte Typen ignoriert der Client. Hinweise tragen keinen Text des Stores; den Satz baut der Client. Der Kopf der Rechte (`entitlements`) nennt `notices_seq`, damit der Client nur bei Bedarf abfragt. Höchstens 500 je Konto.

## A17 Zugangsbereiche, Bereich `members` und Rechte je Gerät *(Änderung 2027-01-J2)*

**Grundsatz:** Nichts über nicht öffentliche Inhalte erscheint in öffentlichen Dateien: kein Name, keine ID, kein Bild, keine Zahl – weder im Katalog noch in Suchdaten, News, Deltas, Snapshot oder Liste der Datenstücke. Werkzeuge MÜSSEN das vor dem Veröffentlichen prüfen (Leck-Prüfung) und bei einem Fund abbrechen.

**`realms@1`, Bereich `members`:** Inhalte nur für angemeldete Konten. Eigener, flacher Snapshot (`realm: "members"`) unter `{realms}/members/` mit eigenen Katalog- und Inhaltsdateien; der Zeiger `{realms}/members/pointer.json` (Art `realm-pointer`, Rolle `timestamp`) steht auch im Timestamp unter `realms.members`. Abruf mit Token oder `{me}/realm-grant` (JWS `fsip-realm-grant+jwt`). Der Server antwortet unter `{realms}` ohne Anmeldung 401, ohne Recht 404 (nie 403), mit `Cache-Control: private`. `catalog_access: "login"` im Manifest heißt: der öffentliche Katalog ist leer, alles liegt in `members`.

**`spaces@1`, Zugangsbereiche:** Bereichs-ID `s-` + 32 Hex. Jede Datei eines Bereichs liegt versiegelt unter `{pub}/sealed/<hex>` (Magie `FSP1`, AES-256-GCM, Schlüssel je Epoche; Nonce synthetisch aus HMAC-SHA256 über den Klartext mit einem per HKDF-SHA256 abgeleiteten Schlüssel; AAD bindet Server-ID, Bereich und Epoche; Testvektoren `schemas/vectors/spaces-v1.json`). Der Zeiger `{pub}/spaces/<id>/pointer.json` (Art `space-pointer`, Rolle `timestamp`) nennt die versiegelte Wurzel, ihren Klartext-Hash, Version und Epoche. Die Wurzel ist ein flacher Snapshot mit `space` und `sealed` (logischer Name → Hash der versiegelten Datei).

| Stufe | Zugang | Entzug | Einordnung |
| --- | --- | --- | --- |
| `server` (empfohlen) | Code am Server (A8 `redeem`, `grants.spaces`); der Server gibt Bereichsschlüssel nur bei aktivem Recht heraus (`{me}/space-keys/{id}`, `{device}/space-keys/{id}`; unbekannt und fremd beide 404, beendet 403) | je Person, mit Ablauf und Limit | Standard |
| `static` | Link mit Geheimnis `s1.` (A2 Links); Link-Datei `{pub}/links/<locator>.json` mit den Epochenschlüsseln, verschlüsselt mit einem Schlüssel aus dem Link-Geheimnis (HKDF, Salz Server-ID) und optional einer Passphrase (Argon2id, m ≥ 19 MiB, Standard 128 MiB, t = 4) | nur für alle: Link zurückziehen und Schlüssel wechseln (neue Epoche) | **schwächer:** kein Entzug je Person, kein Limit, die Passphrase ist offline ratbar; Werkzeuge MÜSSEN das anzeigen und verlangen für eigene Passphrasen mindestens 16 Zeichen und 60 Bit |

Der Ortsschlüssel (`locator`) ist HKDF(Link-Geheimnis) und verrät das Geheimnis nicht. Ein zurückgezogener Link wird zu `{}`. Der Client hält entsperrte Bereiche verschlüsselt auf dem Gerät, unabhängig vom Konto.

**`device@1`, Rechte je Gerät:** Codes können „nur auf diesem Gerät“ gelten (`holders: ["device"]`). Das Gerät weist sich mit einem eigenen Schlüssel über DPoP-Nachweise ohne Token aus (Server-Nonce, Zeitfenster 300 s); Halter ist `device:<jkt>`. Endpunkte unter `{device}`: `/`, `/redeem`, `/entitlements`, `/keys/{item}`, `/space-keys/{id}`. Übertragen auf ein Konto: `POST {me}/device-transfer` mit einer vom Geräteschlüssel signierten Zusicherung (JWS `fsip-device-transfer+jwt`, gebunden an Konto, Server und Zeit); danach hält das Gerät nichts mehr selbst. Nicht übertragbare Codes (`transferable: false`) bleiben auf dem Gerät.

**Veröffentlichen über `admin@1`:** Versiegelte Stücke (`{pub}/sealed/<hex>`) und der Baum `{realms}/members/…` sind hochladbar wie andere inhaltsadressierte Dateien. Link-Dateien und Zeiger kommen nur mit `publish` (`files`, `scoped_complete`): Signiert der Server den Timestamp, sendet das Werkzeug nur die Nutzlast der Zeiger und der Server signiert sie (nur Rolle `owner`, Ablauf höchstens 400 Tage); sonst müssen sie mit dem Timestamp-Schlüssel der Root signiert sein. *(Änderung 2027-01-J)* Ein Server mit `renews_areas` erneuert die Zeiger danach selbst (A14 „Online-Rollen auf dem Server“).

## B1 Prüfsiegel und Badges

Teil B ist nicht Teil des Protokolls. Er beschreibt, wie der Referenz-Client und das Umfeld mit den Daten aus Teil A umgehen sollen. Andere Clients dürfen es anders lösen.

### Wer prüfen darf

- Der Client hat eine **Liste anerkannter Prüfstellen** mit deren Schlüsseln. Sie wird wie ein Release über FSIP verteilt und ist signiert.
- Aufnahme in die Liste nur über ein öffentliches Verfahren mit veröffentlichten Kriterien, ähnlich wie bei Zertifizierungsstellen im Web.
- Eine Firmen-Policy kann eigene Prüfstellen hinzufügen oder alle anderen entfernen.
- Die erste Prüfstelle sollte eine eigene Gesellschaft sein, getrennt vom Herausgeber des Clients. Sonst kann ein kostenpflichtiges Siegel den kostenlosen Client unter die vollen Pflichten des Cyber Resilience Act bringen.

### Welche Badges der Client zeigt

| Badge | Bedingung | Wo sichtbar |
| --- | --- | --- |
| Verwaltet | Server ist per Policy eingetragen | Serverliste |
| Domain bestätigt | TLS gültig und Nachweis `domain` oder DNS-Eintrag mit der Server-ID | Serverliste |
| Herausgeber bestätigt | Gültiger Nachweis `publisher` einer anerkannten Prüfstelle | Serverliste, Produktseite |
| Automatisch geprüft | Gültiger Nachweis `content-scan` für genau das installierte Release | Produktseite, Bibliothek |
| Manuell geprüft | Gültiger Nachweis `manual-review` für genau das installierte Release | Produktseite, Bibliothek |
| Unbekannt | Keiner der obigen | Serverliste, mit Warnung |
| Schlüssel geändert | Root ohne gültigen Übergang gewechselt | Serverliste, rot, Downloads gesperrt |

**Regeln**

1. Ein Badge entsteht nur aus geprüften Signaturen, nie aus Text, den ein Server schickt.
2. Abgelaufene oder gesperrte Nachweise ergeben kein Badge. Der Client gleicht Sperrlisten mindestens täglich ab.
3. Ein neues Release ohne neuen Nachweis verliert die Release-Badges, der Herausgeber-Badge bleibt.
4. Ähnelt ein unbestätigter Servername einem bestätigten Herausgeber (z. B. „Micros0ft“), zeigt der Client statt des Namens die Domain und eine Warnung.
5. Siegel-Texte sind eng formuliert: „Herausgeber bestätigt am … von …“, nie „sicher“. Ein Klick zeigt Prüfstelle, Datum und Kriterien.

### Selbst nachprüfen

Jeder Nachweis und jedes Manifest ist normales JSON mit Ed25519-Signatur. Der Referenz-Client bietet `fsip verify <app>`, `fsip manifest show <app>` und `fsip attest show <app>`. Die Spezifikation enthält eine Anleitung, wie man das ohne Client mit Standardwerkzeugen prüft.

*(Änderung 2027-01-E)* Die Liste anerkannter Prüfstellen, Sperrlisten und Länderprofile verteilt der Herausgeber eines Clients über seinen eigenen, signierten Weg (z. B. mit dem Programm-Paket). Store-Server DÜRFEN sie nicht beglaubigen.

## B2 Anmeldedaten im Client speichern

Der Client merkt sich pro Server und pro Betriebssystem-Nutzer, dass jemand angemeldet ist. Geheimes liegt nur im Schlüsselspeicher des Betriebssystems, nie in normalen Dateien.

| Was | Wo | Schutz |
| --- | --- | --- |
| Refresh-Token | Windows Anmeldeinformationsverwaltung, macOS Schlüsselbund, Linux Secret Service | Verschlüsselt durch das OS, nur für diesen Nutzer |
| DPoP-Schlüssel (einer pro Server) | TPM unter Windows, Secure Enclave unter macOS, sonst Schlüsselspeicher | Nicht exportierbar, wo die Hardware es kann |
| Access-Token | Nur im Arbeitsspeicher | Nie auf der Festplatte |
| Sitzungsinfo (Name, Gruppen, Ablauf) | Lokale Datenbank | Nicht geheim |
| Entitlements | Lokale Datenbank | Signiert, daher nicht fälschbar |
| Gemerkte Root-Fingerabdrücke, höchste `seq` je Kanal, höchste gesehene Serverzeit | Lokale Datenbank | Im verwalteten Modus in einem nur für Admins beschreibbaren Ordner |
| Inhaltsschlüssel für vorab geladene Releases | Schlüsselspeicher des Betriebssystems | Wie Refresh-Token |

Gibt es unter Linux keinen Secret Service, speichert der Client keine dauerhafte Anmeldung. Der Nutzer meldet sich dann bei jedem Start neu an.

### Zustände einer Anmeldung

| Zustand | Wann | Was der Client tut |
| --- | --- | --- |
| Angemeldet | Refresh-Token vorhanden und zuletzt erfolgreich erneuert | Erneuert still im Hintergrund, kurz bevor das Access-Token abläuft |
| Offline | Erneuerung scheitert am Netz | Nutzt die letzte Entitlement-Liste bis `offline_until`, zeigt „offline“ beim Server |
| Abgelaufen | Server lehnt das Refresh-Token ab oder `session_expires` ist erreicht | Zeigt „Anmeldung abgelaufen“ in der Serverliste, fragt erst bei der nächsten Aktion nach neuer Anmeldung |
| Widerrufen | Ereignis `session.revoked` oder Abmelden | Löscht Token, Schlüssel und persönliche Daten dieses Servers |
| Gesperrt durch Policy | Policy verbietet den Server oder die Methode | Zeigt den Grund, keine Anmeldung möglich |

**Nach dem Abmelden** *(ersetzt, siehe Änderung 2027-01-E unten)*: Installierte Inhalte bleiben auf der Platte und nutzbar.

**Mehrere Konten pro Server** sind möglich, eines ist jeweils aktiv. Jedes hat eigene Token und einen eigenen DPoP-Schlüssel.

*(Änderung 2027-01-E)* **Neue Fassung (ersetzt den ersten Absatz, die Tabelle, „Nach dem Abmelden“ und „Mehrere Konten pro Server“):**

Der Client merkt sich pro Server und pro Betriebssystem-Nutzer, dass jemand angemeldet ist. Geheimnisse liegen nur im Schlüsselspeicher des Betriebssystems. Persönliche Daten liegen in der lokalen Datenbank nur verschlüsselt, mit einem Schlüssel aus dem Schlüsselspeicher.

| Was | Wo | Schutz |
| --- | --- | --- |
| Refresh-Token | Schlüsselspeicher des Betriebssystems | Durch das Betriebssystem, nur für diesen Nutzer |
| DPoP-Schlüssel (einer je Server und Konto) | TPM, Secure Enclave, sonst Schlüsselspeicher | Nicht exportierbar, wo die Hardware es kann |
| Access-Token | Nur im Arbeitsspeicher | Nie auf der Festplatte |
| Inhaltsschlüssel | Schlüsselspeicher, je Konto | Wie Refresh-Token |
| Datenschlüssel (einer je Server und Konto) | Schlüsselspeicher, nur lokal | Wie Refresh-Token |
| Sitzungsinfo, Entitlements, Bestellungen, Feeds, Dateien und Bilder aus Bereichen, Suchindex der Bereiche, zuletzt Angesehenes | Lokale Datenbank | Verschlüsselt mit dem Datenschlüssel |
| Öffentlicher Cache | Lokale Datenbank | Nicht geheim, signiert |
| Root-Fingerabdrücke, Höchststände, höchste Serverzeit | Lokale Datenbank | Nicht geheim. Im verwalteten Modus in einem nur für Admins beschreibbaren Ordner |
| Bibliothek (Name, Icon, Version, Ort, Konto-Hash) | Lokale Datenbank | Nicht verschlüsselt, damit Installiertes ohne Anmeldung nutzbar bleibt |

Gibt es keinen Schlüsselspeicher, speichert der Client weder eine dauerhafte Anmeldung noch persönliche Daten auf der Platte.

**Grenze:** Die Verschlüsselung schützt Kopien der Datenbank, andere Nutzer des Rechners und Reste nach dem Abmelden. Gegen Programme, die mit den Rechten desselben Nutzers laufen, schützt sie nicht.

**Nach dem Abmelden** bleiben installierte Inhalte auf der Platte und nutzbar. Inhalte, deren Updates eine Anmeldung brauchen, zeigen „Updates pausiert – anmelden“. Spielstände bleiben unberührt.

**Konten pro Server:** Das Protokoll erlaubt mehrere Konten je Server, jedes mit eigenen Token, eigenem DPoP-Schlüssel und getrennt gespeicherten Daten. Der Referenz-Client führt je Server und Betriebssystem-Nutzer ein Konto zur Zeit. Ein Kontowechsel ist Abmelden und Anmelden; die Daten des vorigen Kontos werden dabei gelöscht. Die Bibliothek merkt sich je Inhalt, unter welchem Konto (als Hash) er installiert wurde. Hat das neue Konto kein Recht daran, bleiben die Inhalte nutzbar, erhalten aber keine Updates.

**Zustand „Abgelaufen“ (ersetzt die Tabellenzeile):** Server lehnt das Refresh-Token ab oder `session_expires` ist erreicht → löscht Kontodaten und Schlüssel wie beim Widerruf, zeigt „Anmeldung abgelaufen“ an Serverliste, Bibliothek und wartenden Downloads, fragt erst nach einer Handlung des Nutzers nach neuer Anmeldung. Öffentliche Inhalte aktualisieren sich weiter.

## B3 Ablaufzeiten und Erneuerung

Alles mit Vertrauen hat ein Ablaufdatum. So bleibt ein gestohlener oder veralteter Schlüssel nur begrenzt nützlich. Die Werte sind Empfehlungen, der Server legt sie fest, eine Policy kann sie verkürzen.

| Was | Empfohlene Dauer | Bei Ablauf | Erneuerung |
| --- | --- | --- | --- |
| Access-Token | 5–15 Minuten | Neue Anfrage scheitert mit 401 | Still per Refresh-Token |
| Refresh-Token | 30–90 Tage, gleitend | Zustand „Abgelaufen“ | Neue Anmeldung |
| Sitzung (`session_expires`) | Vom Server, z. B. 30 Tage, Firmen kürzer | Zustand „Abgelaufen“ | Neue Anmeldung |
| Entitlement-Liste (`expires`) | 1 Tag | Client holt neue Liste | Automatisch |
| Offline-Schlüssel (`offline_until`) | 7–30 Tage | Installieren, Aktualisieren und Reparieren geschützter Inhalte ohne Verbindung nicht mehr möglich. Installiertes startet weiter | Einmal online gehen |
| `timestamp` | 1 Tag | Keine neuen Downloads | Automatisch, der Server signiert neu (mit eigenem Online-Schlüssel, A14; sonst `fsip renew` beim Betreiber) *(Änderung 2027-01-F)* |
| `snapshot` | 7 Tage | Keine neuen Downloads | Automatisch |
| `targets` | keine eigene (A6) | Keine neuen Downloads | Server signiert neu |
| `root` | 1 Jahr | Keine neuen Downloads, installierte Inhalte bleiben nutzbar | Neue Root-Fassung, signiert von alter und neuer Schwelle |
| Nachweis einer Prüfstelle | Von der Prüfstelle, z. B. 1 Jahr | Badge verschwindet | Neu prüfen lassen |
| Liste der Prüfstellen und Sperrlisten | 7 Tage | Keine Prüf-Badges mehr | Mit der nächsten Fassung des Clients bzw. über den Verteilweg seines Herausgebers |
| TLS-Zertifikat des Servers | Nach Zertifizierungsstelle, künftig 47 bis 200 Tage | Keine Verbindung | Sache des Server-Betreibers |

**Erinnerungen für Betreiber:** Der Referenz-Server und `fsip-pack` sollen 14 Tage vor Ablauf von `targets` und `root` warnen. Der Client zeigt Nutzern nichts davon, solange es noch gültig ist.

**Uhrzeit:** Gegen welche Zeit Abläufe geprüft werden, regelt A4 unter „Gesicherte Zeit“ verbindlich.

## B4 Länderprofile

Ein Länderprofil beschreibt, welche Angaben ein Client für Nutzer in einem Land anzeigen und welche er verlangen soll. Profile sind signierte Dateien des Client-Herausgebers und werden wie die Liste der Prüfstellen verteilt. Neue Länder erfordern keine Änderung des Protokolls. ~~Zum Start gibt es nur das Profil für Deutschland.~~

*(Änderung 2027-01-I)* **Format, Verteilung, Aktivierung** (Entwurf, keine Rechtsberatung; Erläuterung in `docs/country-profiles.md`)

1. Ein Länderprofil ist eine JSON-Datei im Format `country@1` (Schema `country-profile`): Kopf (`code`, `version`, `as_of`, `review_by`, `status`, `risk_level`, `inherits`, `not_legal_advice: true`), Abschnitte `operator`, `purchase`, `subscription`, `tax`, `age_ratings`, `privacy`, `accessibility`, `languages`, `high_risk`, Einzelregeln `rules` (`id`, `level`, `actor`, `client_action`, `when`, `fields`, `basis`, `confidence`, `sources`) und Fragen `checklist`. Profile erben über `inherits`: Abschnitte des Landes überschreiben die des Basisprofils feldweise, Texte je Sprache als Ganzes, `rules`, `checklist` und `sources` nach `id`.
2. Der Herausgeber des Clients liefert die Profile mit dem Client aus. Ein signierter Index (DSSE, `payloadType` `application/vnd.fsip.country-profile-index+json`) bindet jedes Profil mit Fassung und SHA-256. Der Client prüft Signatur, Hashes und Schema; schlägt etwas fehl, wendet er kein Profil an. Store-Server verteilen keine Profile.
3. **Angeboten, nicht erzwungen.** Anzeigen (Altersfreigabe, Anbieterangaben, Preise mit Steuerhinweis, Datenschutz- und Rechtslinks) zeigt der Client immer, wenn Angaben vorhanden sind. Sperren und Pflichtabläufe (`client_action` `block_purchase`, `block_feature`, `filter`; gesetzliche Knopftexte, Pflicht-Zustimmungen) greifen nur bei **aktiviertem** Profil: der Store erklärt es in `legal.profiles`, die Policy des Geräts verlangt es (`legal.apply_profiles`), oder der Nutzer schaltet „Always apply country rules“ ein. Für Mitgliedstaaten ohne eigenes Profil gilt das Profil `EU`.
4. Ist kein Profil aktiviert, DARF der Client Käufe nicht allein deshalb sperren; er SOLL vor dem Kauf zeigen: „Dieser Store erklärt nicht, die Vorgaben für dein Land einzuhalten.“
5. Regeln mit `confidence: "unclear"` sperren nie. Ist `review_by` überschritten, gilt `block_purchase` nur als Warnung und das Profil wird als veraltet gekennzeichnet. Stand und der Hinweis „keine Rechtsberatung“ sind auf der Seite „Anbieter und Recht“ zugänglich. Der Client erweckt nie den Eindruck, ein Store sei „rechtlich geprüft“.
6. Für Länder mit `subdivision_required` (US, CA) führt der Client das Teilgebiet nach ISO 3166-2 in den Einstellungen und sendet es nur beim Kauf.

*(Änderung 2027-01-J)* **Hinweise für Betreiber**

7. Eine Regel KANN `hint` tragen: `en` (MUSS, ein Satz, höchstens 220 Zeichen, beginnend mit „If you “, nach dem Muster zur Stufe der Regel: `must` „…, you need …“, `should` „…, you should …“, unklare Lage „…, check whether …“; ohne die Wörter „must“, „legal“, „legally“, „compliant“, „compliance“, „guarantee“), `do` (KANN, höchstens 160 Zeichen: was im Werkzeug zu tun ist), `go` (KANN: Feld oder Ansicht, zu der „Fix“ führt), `learn_more` (1 bis 3 Kennungen aus `sources`; die erste SOLL `official: true` tragen) und `source_pending` (Wahrheitswert: eine amtliche Fundstelle ist noch nicht belegt).
8. Quellen tragen zusätzlich `official` (Wahrheitswert), `publisher` und `lang`. Der signierte Index nennt die Hosts, die als amtlich gelten dürfen (`official_hosts`); `official: true` auf einem anderen Host ist ein Fehler.
9. Ist die erste Quelle nicht amtlich, zeigt ein Werkzeug den Satz in der Form „check whether you need …“.
10. Ein Werkzeug, das Hinweise zeigt, MUSS den Satz unverändert zeigen, die Quellen mit Herausgeber und Titel nennen (amtliche zuerst, andere unter „Commentary“), „Not legal advice“ und das Datum `as_of` dazusetzen und Adressen erst nach Anzeige des Hosts öffnen. Nach `review_by` setzt es „This note may be out of date.“ dazu. Es DARF aus Hinweisen keine Aussage ableiten, ein Store erfülle das Recht.
11. Hinweise sind keine Regeln: Was ein Client sperrt, bestimmt weiter allein `client_action` bei aktiviertem Profil.

### Profil DE

*(Änderung 2027-01-I)* Die Regeln gelten nur bei aktiviertem Profil (Nr. 3 oben); Altersfreigabe, Preise und Anbieterangaben werden immer angezeigt.

| Bereich | Regel im Client | Grundlage |
| --- | --- | --- |
| Anbieterangaben | Fehlen bei geschäftsmäßigen Servern Name, Anschrift oder E-Mail im Block `legal`, zeigt der Client einen Hinweis und sperrt Käufe | § 5 DDG |
| Altersfreigabe | Vorrang USK/FSK, dann IARC, dann `*`. `unrated` wird wie 18 behandelt. Anzeige ohne Klicken sichtbar auf der Produktseite. *(2027-01-I)* Die Kennzeichnungspflicht für Film- und Spielplattformen nach § 14a JuSchG greift erst ab einer Million Nutzern in Deutschland; daneben gilt § 5 JMStV | §§ 14, 14a JuSchG, § 5 JMStV |
| Preise | Nur Bruttopreise mit Währung und „inkl. MwSt.“; fehlt `price_type: gross` bei Verbraucherangeboten, kein Kauf | Preisangabenverordnung |
| Bestellung | Button-Text „Zahlungspflichtig bestellen“, sonst kein Kauf | § 312j BGB |
| Widerruf | Pflicht-Checkbox zum Erlöschen bei digitalen Inhalten; Funktion „Vertrag widerrufen“ → „Widerruf bestätigen“ in der Bestellhistorie mit Eingangsbestätigung samt Datum und Uhrzeit | ~~§ 356 Abs. 6~~ § 356 Abs. 5, § 356a BGB *(2027-01-I)* |
| Kündigung | *(2027-01-I)* Abos: „Verträge hier kündigen“ → Bestätigungsseite → „jetzt kündigen“, sofortige Bestätigung | § 312k BGB (Geltung für einen Desktop-Client offen) |
| Melden | „Inhalt melden“ auf jeder Produktseite, über `reports` oder den Nutzerkontakt. *(2027-01-I)* Pflicht nur für Stores, die Inhalte Dritter speichern (`legal.dsa.hosting`); sonst Empfehlung | Art. 16 DSA |
| Märkte | Land des Nutzers aus den Einstellungen (Standard: Region der Systemsprache), keine IP-Ortung; Inhalte außerhalb von `markets` ausblenden *(Änderung 2027-01-F)* | – |

Die Profile setzen nur durch, was der Client anzeigt und zulässt. Die rechtliche Verantwortung für die Angaben bleibt beim Server-Betreiber.

*(Änderung 2027-01-E)* Zu Profil DE, Zeile „Altersfreigabe“: Plakette und Text der Stufe stehen ohne Klicken sichtbar oben auf der Produktseite und auf Store-Kacheln, die Gründe direkt daneben. Ein Kennzeichen-Bild wird gezeigt, wenn vorhanden. Ohne Einstufung keine Plakette; intern gilt `unrated` weiter wie ab 18.

*(Änderung 2027-01-I)* **Weitere Profile (Entwurf):** EU (Basis), FR, ES, IT, GB, US, CA, MX, JP und RU (`risk_level: "high"`, standardmäßig ausgeschlossen, A6). Inhalt, Sicherheitsgrade und Quellen stehen in den Profildateien und in `docs/country-profiles.md`.

## Teil C: Aufbau eines Clients

Teil C legt fest, was ein Client können und einhalten MUSS, um sich „FSIP-konform“ nennen zu dürfen. Ziel ist ein offizieller Referenz-Client für alle. Wer will, kann trotzdem einen eigenen Client schreiben, mit denselben Bibliotheken und denselben Pflichten.

### C1 Bestandteile

| Bestandteil | Aufgabe | Läuft mit |
| --- | --- | --- |
| Oberfläche | Serverliste, Store-Seiten, Bibliothek, Einstellungen | Nutzerrechten |
| Kern | Protokoll, Vertrauenskette, Login, Downloads, Policy | Nutzerrechten, im Hintergrund weiterlaufend |
| Installationshelfer | Führt nur die Installationsschritte aus, die Admin-Rechte brauchen | Admin-Rechten, nur bei Bedarf gestartet |

- Die Oberfläche sieht nie Token oder Schlüssel. Sie fragt den Kern.
- Der Installationshelfer ist ein eigenes, signiertes Programm. Er nimmt nur Schritte aus einem Release-Manifest an, dessen Signatur er selbst noch einmal prüft. Freie Befehle oder Pfade nimmt er nie an.
- Der Kern darf auch ohne geöffnetes Fenster laufen, damit Updates im Hintergrund funktionieren. Die Policy kann das abschalten.

### C2 Sicherheitspflichten

Ein konformer Client MUSS:

1. Die Vertrauenskette genau wie in A4 prüfen, in der festen Reihenfolge, und bei jedem Fehler beim letzten geprüften Stand bleiben.
2. Jedes Datenstück vor dem Entpacken prüfen und Pfade wie in A7 begrenzen.
3. Niemals Code, HTML oder Skripte vom Server in seinem eigenen Prozess ausführen. Apps startet er nur auf ausdrückliche Anweisung des Nutzers oder der Policy.
4. Anmeldung und Zahlung nur im System-Browser durchführen.
5. Token, Refresh-Token, Inhaltsschlüssel und Datenschlüssel nur im Schlüsselspeicher des Betriebssystems ablegen, mit einem eigenen DPoP-Schlüssel je Server.
6. Die Zonenregel einhalten: Ein Server aus dem Internet DARF den Client nie zu Adressen im lokalen Netz oder Intranet schicken. Verweise dorthin werden blockiert.
7. Die Policy des Betriebssystems über jede Angabe eines Servers stellen.
8. Vor dem ersten Start einer App von einem Server ohne Herausgeber-Nachweis eine Bestätigung einholen.
9. Sich nie auf Veranlassung oder mit Daten eines Servers aus der Serverliste aktualisieren. Die Aktualisierung des Clients selbst ist nicht Teil von FSIP (C5). *(Änderung 2027-01-E)*
10. Telemetrie nur nach Zustimmung senden und in Protokolldateien nie Token, Schlüssel oder persönliche Daten schreiben.
*(Änderung 2027-01-E)* Außerdem MUSS ein konformer Client:

11. Daten aus Bereichen getrennt je Server und Konto speichern: Dateilisten, geprüfte Dateien, Bilder, Suchindex, bedingte Abrufe (ETag), zuletzt Angesehenes. Daten des öffentlichen Baums bleiben kontounabhängig.
12. Inhaltsschlüssel je Konto ablegen.
13. Alle Daten, die er für ein Konto speichert, mit einem zufälligen Schlüssel je Server und Konto verschlüsseln (authentifizierte Verschlüsselung mit mindestens 256 Bit; jeder Satz gebunden an Server, Konto und seinen Namen). Beim Abmelden, bei `session.revoked`, bei abgelehntem Refresh-Token und beim Kontowechsel MUSS er zuerst diesen Schlüssel und danach die Daten löschen. Namen von Bereichsinhalten DÜRFEN in der Datenbank nicht im Klartext stehen, ausgenommen die Bibliothek installierter Inhalte.
14. Meldet sich am selben Server ein anderes `sub` an und der Client führt keine getrennten Konten, zuerst alle Daten des vorigen Kontos nach Nr. 13 behandeln.
15. Im Zustand „Abgelaufen“ und nach `offline_until` Bereichsinhalte nicht anzeigen, bis wieder online geprüft ist.
16. Die Höchststände (`revision`, Snapshot- und Dateiversionen) über die Abmeldung hinaus behalten, abgelegt unter einem Hash aus Server-ID und `sub`.
17. Nie Bereiche abfragen, die weder der Timestamp noch ein geprüfter Zeiger nennt.
18. Keinem Server mitteilen, welche anderen Server eingetragen oder welche Inhalte anderer Server installiert sind, und keinen Server wegen eines Vorgangs auf einem anderen Server kontaktieren, außer für `runtime.ref` (A7).

*(Änderung 2027-01-J)* Außerdem MUSS ein konformer Client:

19. FSIP-Links (A4) nur als Bitte behandeln, etwas zu öffnen: keine Handlung ohne Bestätigung, Geheimnisse aus Links nur im Arbeitsspeicher, nie ein Link als Rücksprung einer Anmeldung oder Zahlung.
20. Titel von Beiträgen und alle Texte aus `feedback@1` nur als Text darstellen (A6 „News“, A16).

Ein konformer Client SOLL Apps optional in einer Sandbox des Betriebssystems starten können (Windows AppContainer, macOS App Sandbox, Linux bubblewrap) und das per Policy erzwingbar machen.

### C3 Lebenszyklus eines Inhalts

| Zustand | Was der Client tut |
| --- | --- |
| Nicht installiert | Zeigt Produktseite, fragt beim Installieren nach dem Ort (Vorschlag aus Policy oder Standard) |
| Wird geladen | Lädt Datenstücke in einen Staging-Ordner, setzt nach Abbruch fort |
| Installiert | Startet, verschiebt, repariert, deinstalliert auf Wunsch |
| Update verfügbar | Zeigt Changelog und Größe, lädt je nach Einstellung automatisch |
| Update bereit | Alle neuen Datenstücke liegen geprüft im Staging, Umschalten wartet |
| Wird umgeschaltet | Tauscht atomar aus, behält die alte Version bis zum ersten erfolgreichen Start |
| Läuft | Kein Umschalten, solange die App läuft |
| Update nötig | Pflicht- oder Sicherheits-Update liegt vor. Hauptknopf „Aktualisieren und starten“, Grund wird angezeigt *(Änderung 2027-01-E)* |
| Zugriff beendet | Recht beendet (A8). Starten und Deinstallieren möglich, keine Updates, Grund und gegebenenfalls „Deinstallieren“ nach `on_revoke` |
| Updates pausiert | Abgemeldet, Anmeldung abgelaufen, Server entfernt oder Hintergrund-Updates aus. Starten möglich |
| Beschädigt | Hash-Prüfung schlägt fehl, Reparatur lädt nur kaputte Datenstücke neu |

**Updates wie bei Steam**

1. Der Client erfährt über Timestamp oder Live-Hinweis, dass es ein neues Release gibt. Beim Systemstart prüft er einmal sofort.
2. Er lädt nur die geänderten Datenstücke in den Staging-Ordner, auch während die App läuft.
3. Umgeschaltet wird erst, wenn die App beendet ist. Der Client kennt laufende Apps, weil er sie selbst startet und den Prozess verfolgt. Bei Apps, die außerhalb gestartet wurden, prüft er, ob Dateien im Installationsordner in Benutzung sind.
4. Bei `required` und `security` bietet er vor dem nächsten Start das Update an (A7). Bei `required_by` erinnert er bis zur Frist und verfährt danach genauso. *(Änderung 2027-01-E: keine Startsperre)*
5. Schlägt der erste Start nach einem Update fehl, bietet er die Rückkehr zur alten Version an.
6. Der Nutzer kann automatische Updates je Inhalt ein- und ausschalten. Bandbreite, Zeitfenster und Verhalten bei getakteter Verbindung und Akkubetrieb stellt er für den ganzen Client ein (C3a). Die Policy kann das übersteuern. *(Änderung 2027-01-E)*

**Deinstallieren:** Der Client macht alle Installationsschritte rückgängig, löscht den Installationsordner und fragt vorher, ob Spielstände aus `save_paths` gesichert oder gelöscht werden sollen.

*(Änderung 2027-01-J1)* **Komponenten und Add-ons verwalten:** Der Client MUSS dem Nutzer zeigen, welche Komponenten und Add-ons eines Inhalts installiert sind, und jede einzeln installieren und entfernen lassen, auch nach der Erstinstallation. Änderungen laufen als Auftrag über die Download-Verwaltung (C3a) mit Staging und atomarem Umschalten; die vorige Auswahl bleibt wie eine vorige Fassung für die Rückkehr.

### C3a Download-Verwaltung *(Änderung 2027-01-E)*

Ein konformer Client MUSS:

1. Alle Downloads aller Server über eine gemeinsame Verwaltung führen, die `delivery.max_parallel` je Host und A9 „Last und Wiederholung“ einhält.
2. Aufträge, die der Nutzer ausgelöst hat, vor automatischen Aufträgen ausführen.
3. Aufträge und ihren Fortschritt dauerhaft speichern und nach einem Neustart fortsetzen, ohne geprüfte Datenstücke neu zu laden.
4. Vor Beginn eines Auftrags den freien Speicher prüfen und bei Mangel warten statt wiederholen.
5. Für jeden wartenden Auftrag den Grund anzeigen können.

Ein konformer Client SOLL: automatische Aufträge bei getakteter Verbindung und bei niedrigem Akkustand aufschieben, ein Bandbreitenlimit und ein Zeitfenster für automatische Aufträge anbieten und beides per Policy festlegbar machen.

Zustände und Wartegründe des Referenz-Clients (Datenvertrag, nicht Protokoll): `queued`, `active`, `paused`, `waiting` (mit `wait_reason`: `window`, `metered`, `battery`, `running_app`, `backoff`, `rate_limited`, `maintenance`, `disk_space`, `needs_login`, `offline` und `retry_at`), `verifying`, `ready`, `applying`, `done`, `failed`, `canceled`.

### C5 Aktualisierung des Clients *(Änderung 2027-01-E)*

1. Die Aktualisierung des Clients selbst ist nicht Teil von FSIP. Ein Client wird über die üblichen Wege verteilt und aktualisiert: Installer bzw. Download des Herausgebers, Paketquellen (z. B. apt/dnf, winget, Homebrew) oder Geräteverwaltung und Softwareverteilung (MDM, Intune, Jamf, SCCM).
2. Ein Server aus der Serverliste (Store) DARF den Client nie aktualisieren und kein Client-Programm ausliefern, das der Client ohne den üblichen Installationsweg ersetzt. Ein Client MUSS jede Installation ablehnen, die in seinen eigenen Programmordner schreiben würde.
3. Ein Server DARF vom Client keine bestimmte Client-Version verlangen (A4). `user_action: "update_client"` und ein unbekanntes Profil in `requires` DÜRFEN nur einen Hinweis auslösen („Dieser Server braucht eine neuere Fassung des Clients“), ohne Download und ohne Link, den der Server bestimmt.

### C4 Bibliotheken für eigene Clients

Die Referenz-Implementierung liefert den Kern als eigenständige Bibliotheken. Damit kann jeder einen eigenen Client oder ein Kommandozeilenwerkzeug bauen, ohne Sicherheitslogik selbst zu schreiben:

| Paket (Rust) | Inhalt |
| --- | --- |
| `fsip-protocol` | Datenmodelle, Schemas, Versionsaushandlung |
| `fsip-trust` | Vertrauenskette, DSSE, Signaturen, gesicherte Zeit |
| `fsip-auth` | Anmeldung, DPoP, Schlüsselspeicher des Betriebssystems |
| `fsip-delivery` | Snapshot-Abgleich, Datenstücke, Staging, Reparatur |
| `fsip-install` | Installationsvokabular, Installationshelfer, Deinstallation |
| `fsip-policy` | Lesen und Durchsetzen der Policy |

Der Referenz-Client nutzt diese Pakete mit Tauri: Kern in Rust, Oberfläche aus eigenem HTML in der WebView des Systems (WebView2 unter Windows, WKWebView unter macOS, WebKitGTK unter Linux). Vom Server kommt dabei weiterhin nur JSON, nie HTML. Packwerkzeug und Referenz-Server nutzen dieselben Pakete. Bibliotheken für andere Sprachen (z. B. C#) KANN es später geben.

Die Konformitätstests für Clients enthalten einen Test-Server, der gezielt Angriffe spielt: alte Timestamps, ausgetauschte Datenstücke, Pfade mit `..`, fremde Server-IDs, Verweise ins lokale Netz. Ein konformer Client MUSS alle abweisen.

### C6 Benachrichtigungen *(Änderung 2027-01-J)*

Ein konformer Client, der Benachrichtigungen zeigt, MUSS:

1. Jede Benachrichtigung aus einem bekannten Typ und geprüften oder selbst erzeugten Angaben bilden. Text eines Servers DARF er nur als Titel eines signierten Beitrags (A6 „News“) zeigen, gekürzt auf 80 Zeichen, von Steuer-, Richtungs- und unsichtbaren Formatzeichen bereinigt und zusammen mit dem geprüften Namen des Stores. Texte von Nutzern DARF er nicht zeigen.
2. Benachrichtigungen aus `notify` eines Beitrags begrenzen: System-Benachrichtigungen sind standardmäßig aus; je Store höchstens eine System-Benachrichtigung in 24 Stunden und drei in 7 Tagen, nur für `alert` und nur, wenn der Nutzer sie für diesen Store eingeschaltet hat. Beiträge der Art `sale` nur nach gesondertem Einschalten. Für Stores mit unbestätigter Server-ID zeigt er keine. Viele neue Beiträge eines Stores fasst er zu einem Eintrag zusammen.
3. Benachrichtigungen je Store und je Klasse (`security`, `updates`, `downloads`, `access`, `news`) abschaltbar machen, ausgenommen Sicherheitszustände in der Liste des Clients.
4. Verweise aus Benachrichtigungen nur auf Ansichten des Clients richten, nie auf Adressen.
5. Keinen Server kontaktieren, um eine Benachrichtigung zu erzeugen, außer beim ohnehin stattfindenden Abgleich, und keinem Server mitteilen, ob eine Benachrichtigung gezeigt, gelesen oder verworfen wurde.
6. Persönliche Benachrichtigungen wie Kontodaten speichern (C2 Nr. 13) und beim Entfernen eines Servers löschen.

Persönliche, typisierte Hinweise eines Servers an ein Konto (`notices@1`, `GET {me}/notices`) sind für eine spätere Fassung vorgesehen.

## Teil D: Aufbau eines Servers

Wie ein Server intern gebaut ist, schreibt das Protokoll nicht vor. Teil D beschreibt drei Wege, die die Referenz-Implementierung fertig mitbringt, und die Sicherheitspflichten, die jeder Server unabhängig vom Weg einhalten MUSS. Ziel: Ein Indie-Entwickler soll ohne Server-Kenntnisse in einer Stunde einen sicheren Store haben.

### D1 Drei Wege

| Weg | Für wen | Was man braucht | Was geht |
| --- | --- | --- | --- |
| Statisch mit `fsip-pack` | Indie, kostenlose Inhalte, Verkauf über Lizenzschlüssel | Webspace oder CDN, ein Kommandozeilenwerkzeug | Katalog, Releases, Updates, Changelogs, Verkauf ohne Backend (A8) |
| Fertiger Referenz-Server | Indie mit Konten, Uni, kleine Firma | Ein Rechner mit Docker | Alles: Login, Berechtigungen, Bestellungen, Live-Hinweise |
| Server-Bibliothek | Firmen und Plattformen mit eigenem System | Eigene Entwickler | FSIP an bestehende Kontodaten und Shops anbinden |

**Der statische Weg Schritt für Schritt**

1. `fsip init` legt den Server an und erzeugt alle Schlüssel. Der Root-Schlüssel wird verschlüsselt gespeichert und SOLL danach auf einen USB-Stick oder als Papier-Backup ausgelagert werden.
2. `fsip add --item de.studio.spiel ./build` nimmt einen Build-Ordner auf.
3. `fsip release --channel stable --changelog changelog.md` erzeugt ein neues Release: Datenstücke, Manifest, Release-Liste, Snapshot, Timestamp, alles signiert.
4. `fsip publish` lädt nur die neuen Dateien auf den Webspace oder das CDN hoch.
5. Spieler fügen die Adresse im Client hinzu. Beim nächsten Release reicht wieder Schritt 2 bis 4, der Client verteilt das Update selbst.

Der Timestamp muss vor Ablauf erneuert werden. `fsip renew` erledigt das. Wer keinen regelmäßigen Lauf einrichten will, wählt eine lange Gültigkeit (A4). *(Änderung 2027-01-F)* Mit dem Referenz-Server und `admin@1` entfällt das: Der Server hält einen eigenen `timestamp`-Schlüssel und erneuert selbst (A14). Ein Admin-Werkzeug wie FSIP Studio lädt fertig signierte Stände über `{admin}` hoch, statt Dateien per rsync zu kopieren.

### D2 Sicherheitspflichten jedes Servers

Ein konformer Server MUSS:

1. Jede Anfrage an `{me}` vollständig prüfen: Token gültig, Zielangabe ist dieser Server, Bindung per DPoP oder mTLS passt, DPoP-Nachweis nicht wiederverwendet.
2. Inhaltsschlüssel, Chunk-Zugriffszeichen und persönliche Daten nur nach Prüfung der Berechtigung herausgeben. Im Zweifel ablehnen.
3. Für geschützte Inhalte nur verschlüsselte Datenstücke ausliefern (A7).
4. Den Root-Schlüssel offline halten. Online-Schlüssel (`timestamp`, `snapshot`, `entitlements`) SOLLEN in einem Schlüsselspeicher oder Hardware-Modul liegen. *(Änderung 2027-01-F)* `targets`- und Herausgeber-Schlüssel DÜRFEN NICHT auf dem Server liegen, wenn er `admin@1` anbietet; er prüft hochgeladene Stände nach A14, statt sie zu signieren.
5. Meldungen des Zahlungsdienstleisters nur mit geprüfter Signatur annehmen und Bestellungen idempotent verarbeiten.
6. Anfragen begrenzen, besonders Login, Einlösen, Bestellen und Meldungen.
7. TLS 1.3 nutzen und in Protokolldateien keine Token, Schlüssel oder Zahlungsdaten speichern.

**Sicher ab Werk:** Die Server-Bibliothek ist so gebaut, dass ein Entwickler die Prüfungen nicht vergessen kann. Ein Endpunkt unter `{me}` lässt sich nur mit eingebauter Token-Prüfung registrieren, und die Herausgabe von Schlüsseln läuft nur über eine Funktion, die die Berechtigung abfragt. Wer das umgeht, muss es ausdrücklich abschalten.

### D3 Prüfen und Betreiben

- **Konformitätstests für Server:** Ein Testwerkzeug greift den eigenen Server an: Schlüssel ohne Berechtigung holen, Token für einen anderen Server verwenden, DPoP-Nachweis wiederholen, Bestellung doppelt bestätigen, Datenstücke unverschlüsselt suchen. Erst wenn alles abgewiesen wird, gilt der Server als konform.
- **Inspector:** Zeigt für jeden Server, was er anbietet, ob alle Signaturen stimmen und wann Schlüssel ablaufen.
- **Betrieb:** Referenz-Server und `fsip-pack` warnen vor ablaufenden Schlüsseln, unterstützen Schlüsselwechsel ohne Ausfall und erzeugen auf Wunsch Offline-Pakete.

*(Änderung 2027-01-E)* **Ergänzungen für Server:**

- Beendete Rechte bleiben mindestens 90 Tage mit `state: "ended"`, `ended_reason` und `ended_at` in der Liste; die `revision` steigt. Schlüssel, Zugriffszeichen und Streams für beendete Rechte verweigert der Server mit 403 `entitlement_revoked`.
- 429 und 503 tragen `Retry-After`, auch an statischen Adressen; `delivery.max_parallel` beschreibt, was der Server verträgt.
- Der Server MUSS begrenzen: ohne Anmeldung pro Adresse, mit Anmeldung pro Konto. Er SOLL 404-Antworten unter `{realms}` und `{me}` pro Konto zählen und bei Häufung drosseln.
- *(Änderung 2027-01-F)* Konformitätstests für `admin@1` (falls angeboten): Anfrage ohne, mit falscher und mit wiederholter Signatur → 401; `ts` älter als 60 s → 401; Rolle ohne Recht → 403; Pfad mit `..` oder außerhalb der inhaltsadressierten Ordner → 400; falscher Hash → 422; Veröffentlichung mit kleinerer Version oder fremder Signatur → 409/422 und unveränderter öffentlicher Stand; Kopplungscode zweimal → 401; `{admin}` steht nicht im Server-Manifest.
- *(Änderung 2027-01-J)* Konformitätstests zu `redeem` und `feedback`: unbekannter Code → 404, zweites Einlösen durch dasselbe Konto → 200 mit gleichem Kopf, verbrauchter Code → 410 `code_exhausted`, abgelaufener oder zurückgezogener → 410 `code_expired`, falsche Passphrase → 403 ohne Angabe verbleibender Versuche, Flut von Fehlversuchen → 429 mit `Retry-After` und pausierter Code; Bewertung außerhalb der Skala → 400, ohne Recht bei `who: owners` → 403, Rumpf über 1 KiB → 413, anderer Inhaltstyp als JSON → 415, `summary` mit mehr als 50 Inhalten → 400, Zusammenfassung ohne `mean` unter drei Stimmen.
- Konformitätstests (D3): Schlüssel nach Rückerstattung → 403; Liste enthält `ended` mit Grund; kein `run`; 429 trägt `Retry-After`; Range korrekt (206); `badge` nur mit `authority`/`iarc`; Namen aus dem Bereich nicht im öffentlichen Baum; `Cache-Control: private` unter `{realms}`.

## Offene Punkte dieser Fassung

*(Änderung 2027-01-J1, Vermerke zu späteren Teilen, entschieden am 14.12.2026)*

- [x] **Zugangsbereiche (`spaces@1`, Teil J2):** *(2027-01-J2: umgesetzt in A17, mit `realms@1` und `device@1`)* kommen einschließlich der Stufe „statisch“. Studio und Dokumentation kennzeichnen die statische Stufe ausdrücklich als schwächer: kein Entzug je Person, kein Limit, die Passphrase ist offline ratbar.
- [x] **Feedback (`feedback@1`, Teil J3):** *(2027-01-J3: Stufe 2 und `notices@1` in A16)* Bewertung ohne Text ist sofort verfügbar *(2027-01-J: als Stufe 1 in A16 umgesetzt)*. Rezensionstext und Kommentare werden vollständig gebaut, sind im Studio standardmäßig aus und lassen sich erst nach Bestätigung einer Checkliste der Betreiberpflichten (DSA, UK Online Safety Act, Moderation) einschalten. Antworten zwischen Nutzern (`replies: "all"`) werden spezifiziert, aber zuletzt und nur nach ausdrücklicher Aktivierung im Studio ausgeliefert; die erste Fassung kennt nur `replies: "publisher"`. Links in Nutzertexten sind nie anklickbar, Avatare anderer Nutzer gibt es nicht.

- [ ] **JSON-Schemas** für jede Datei und jeden Endpunkt als Anhang, darunter Root, Snapshot, Angebote, Bestellungen, Einlösen, Suche, Feeds, Änderungen, Meldungen und `cloud_saves@1`. Sie werden die verbindliche Quelle, aus der Doku, SDKs und Tests entstehen.
- [x] **Länderprofile** (Teil B) mit den Pflichtangaben für DE, EU, UK und USA als eigene, signiert verteilte Datei. *(2027-01-I: elf Profile als Entwurf; offen bleibt die anwaltliche Prüfung je Profil, erst danach `status: "reviewed"`.)*
- [ ] *(2027-01-I)* **Anwaltlich prüfen:** Haftung des Client-Herausgebers für verteilte Profile; Geltung von § 312k BGB und kalifornischem AB 1043 für einen Desktop-Client; Wortlaut der Widerrufsschaltfläche in FR, ES, IT; Einordnung eines Stores nach DSA und Cyber Resilience Act; Reichweite der Russland-Sanktionen für Massenmarkt-Software (Liste in `docs/country-profiles.md`).
- [ ] **Rechtsfrage Bestell-Button:** Ist der Button im Client die verbindliche Bestellung, wenn die Zahlseite danach Betrag und Menge nicht mehr ändern lässt? Anwaltlich klären.
- [ ] **Konformitätstests und Inspector-Werkzeug** zur Spezifikation.
- [ ] *(Änderung 2027-01-J)* **Anwaltlich prüfen:** Einordnung eines Stores mit Bewertungen nach DSA (Hosting oder Plattform) und UK Online Safety Act; System-Benachrichtigungen für Angebote (`sale`) als Werbung; Wortlaut der Hinweise je Profil; die mit `source_pending` markierten Hinweise (RU) brauchen eine belegte amtliche Fundstelle.
- [x] *(Änderung 2027-01-J)* **Später:** `notices@1` (Hinweise an Konten), Rechte je Gerät (`device@1`), Zugangsbereiche (`spaces@1`, Geheimnis `s1.` in Links). *(2027-01-J2/J3: umgesetzt)*
- [ ] *(2027-01-J2)* **Abweichungen der Referenz-Implementierung zur Planung:** die Zuordnung `sealed` steht auf oberster Ebene der Bereichs-Wurzel (nicht in Knoten), Bereichs-Snapshots sind flach; `{me}/realms` ist reserviert, der Abruf des Zeigers läuft über `{me}/realm-pointer`. *(Änderung 2027-01-J)* Zeiger gelten wie der Snapshot (`expiry.snapshot_days`), Bereichs-Wurzeln `expiry.area_days` (Standard 365); der Server erneuert die Zeiger mit seinem Online-Schlüssel (`fsip-serverd`, `admin.renew`), sonst beim Veröffentlichen.
- [ ] *(2027-01-J2/J3)* **Unabhängige Krypto-Durchsicht** der Bereiche (synthetische Nonce, Argon2-Parameter, Bindung von Link, Epoche und Gerät) und **anwaltlich prüfen:** Checkliste der Betreiberpflichten (DSA Art. 16–17, 20, 24; UK Online Safety Act), Teilwiderruf bei Bundles.

**Geklärt in dieser Fassung:** Signatur-Hülle (DSSE), Hash-Schreibweise, Vertrauensaufbau beim ersten Kontakt, feste Aktualisierungsreihenfolge, Token-Ausgabe über den eigenen Authorization Server, Rücksprung über Loopback, Berechnung von `summary_digest`, Rollout-Zuteilung, Name FSIP mit einheitlichen Bezeichnern, Schlüssel-ID als reines Hex und payloadType der Nachweise (A1, A11), Felder der Root-Datei (A4), Katalog-Kopf catalog/0 mit mode sowie Filter als base64url-JSON mit sort, cursor und limit (A6), Felder der Installationsschritte, Sperrliste für Dateiendungen, runtime.ref und env-Präfix (A7), Chunk-Zugriffszeichen als Query-Parameter fsip\_grant (A7), Ableitung und Format von license\_wrapped\_keys (A8), Rümpfe von Bestellung anlegen und bestätigen mit Aufbau von summary (A8), Antwort von redeem als Entitlements-Kopf (A8), Antwort von health (A9), Modul cloud\_saves@1 mit Konfliktverhalten (A11).

***(Änderung 2027-01-E)* Weitere offene Punkte und Ideen:**

- [ ] **Anwaltlich prüfen:** Genügt eine neutrale Textplakette den Kennzeichnungspflichten des Jugendschutzrechts für Anbieter, die darunter fallen? Ist die Nennung der Systemnamen als Text in allen Zielmärkten unbedenklich? Erlischt das Widerrufsrecht bei digitalen Inhalten nach ausdrücklicher Zustimmung (Länderprofil DE)?
- [ ] **Vor Auslieferung prüfen:** Stufen von ClassInd und GRAC gegen die offiziellen Quellen; Verhalten des Schlüsselspeichers unter Windows (nur lokale Ablage, nicht mit servergespeicherten Profilen) und macOS (keine Synchronisation).
- [ ] **Bereiche:** `realms@1` (nur `members`) ist spezifiziert; Gruppen-Bereiche mit Bereichskopf (`realms@2`, `{me}/realms`) sind reserviert.
- [ ] **Flatpak:** eigene Prüfung, ob und wie ein Client mit Installationshelfer in einer Sandbox auslieferbar ist.
- **Idee für später – Laufzeit-Lizenzprüfung in Apps/SDK:** Ein optionales, signiertes Laufzeit-Ticket, das eine Anwendung selbst prüfen kann (z. B. über ein kleines SDK), wenn ein Anbieter die Nutzung bereits ausgelieferter Programme begrenzen will. Bewusst nicht Teil dieser Fassung: FSIP sperrt weder den Start noch prüft der Client zur Laufzeit („Finders Keepers“).
