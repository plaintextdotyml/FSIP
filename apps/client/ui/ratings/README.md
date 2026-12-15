# Local rating mark pack (optional)

This folder can contain **official age rating marks** as image files, which the FSIP client then shows on store
tiles and product pages instead of its neutral text plaque. Order of image sources in the client:

1. this local pack (`ratings.json` + image files),
2. the hash-referenced mark supplied by the server (`label.badge`, product page only),
3. the client's own neutral text plaque ("USK 16").

Without a rating the client shows **no** plaque.

**Important: rights of use.** The marks of USK, FSK, PEGI, ESRB and others are protected signs. Only put files
here that you have the right to use. The rating bodies provide the artwork (USK: company area "Grafikvorlagen",
FSK: service area). The image files **never** belong in the repository or in an archive of the reference
implementation; `.gitignore` excludes them.

## `ratings.json`

```json
{"version": 1,
 "badges": [
   {"system": "USK", "value": "16", "file": "usk-16.png",
    "alt": "USK ab 16 Jahren"}]}
```

- `system` and `value` as in `age_ratings` (case-insensitive; spaces and `+` are ignored: `IARC 12+` → key
  `iarc-12`).
- `file`: plain file name in this folder, only `.png` or `.webp`.
- `alt`: alt text; if missing, the client uses a generated text such as "USK 16, …".

`ratings.example.json` lists all USK and FSK levels without image files. To use it, copy it to `ratings.json` and
put the files next to it.
