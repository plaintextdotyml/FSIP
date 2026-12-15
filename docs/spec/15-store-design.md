# 15. Store Design (`look@1`)

**Status:** Normative for servers, tools, and clients that implement `look@1`.

`look@1` is an optional profile with which a store defines colors, surfaces, shapes, typography, tiles, media, motion, and the structure of its pages.

1. The store **describes** its appearance with data from fixed lists; the client **draws** it.
2. There is no path by which code, markup, or CSS text from the store reaches the client.
3. A store MUST be fully usable without a look. A client without `look@1` shows the default appearance ([Section 6.4](06-catalog-and-layout.md#64-layout)).

## 15.1 Terms

- **Frame:** Everything the client draws in its own colors: the sidebar; the frame bar (store name from the manifest, fingerprint of the server ID, trust icon, "Pause motion", account chip, store menu); the legal line; dialogs, menus, toasts, and tooltips. Account information appears only in the frame. Wherever the client displays an account, it also shows the store's name and the host of `auth.issuer` from the verified manifest, and it loads no address outside `{me}` for this display.
- **Stage:** The area below the frame bar in which the look takes effect. It is hard-clipped and forms its own stacking context.
- **Protected element:** A client control or mandatory disclosure on the stage: the primary button with price and progress, the "…" menu, price, discount, tax notice, age badge, metadata bar, offer and legal box, client notices, tabs, and the pause button on videos. A protected element stands on a **protection plate** whose color the client computes. The look styles protected elements only through `buttons`, and only the buttons named there; everything else about them remains the client's appearance.
- **Resolved look:** The result of the check in the core: only verified values (colors as `#rrggbb` per scheme, contrast decisions, plates, motions as keyframes), which the UI renders without further evaluation.

## 15.2 Document and Retrieval

1. The look is a DSSE envelope with payloadType `application/vnd.fsip.look+json`, role `targets`. Its logical name in the snapshot is `look/v1`; it is retrieved via `GET {pub}/look/{hash}.json`. In `realms@1` it lies under `{realms}/members/look/`; an area MAY have its own look, otherwise the public look applies.
2. The document is at most 256 KiB, with a nesting depth of at most 12, UTF-8 without BOM. Duplicate keys are an error.
3. The server lists `look` (version 1) only under `profiles`, never under `requires`.
4. Top level: `look` (REQUIRED, integer `1`), `schemes` (REQUIRED: `["light"]`, `["dark"]`, or both), `name`, `assets`, `palette`, `type`, `shape`, `density`, `surfaces`, `tiles`, `styles`, `motions`, `product`, `buttons`, `motion_level`, `variants`. Every field except `look` and `schemes` MAY be absent, in which case the client's default applies. The client ignores unknown fields (diagnostic `look.unknown`).
5. If `schemes` has exactly one entry, the stage always shows this scheme; the frame stays in the user's scheme.

## 15.3 Building Blocks of the Look (Summary)

| Part | Content | Limits |
| --- | --- | --- |
| `assets` | File table: key `^[a-z][a-z0-9_]{0,31}$` → `hash`, `kind` (`image`, `pattern`, `vector`, `video`, `anim`, `font`), `mime`, `bytes`; for raster images `w`/`h`; for video `ms`, `fps`, `poster`, `renditions`; for images `alt` or `decorative` | 64 entries. The look refers to files only through keys; hashes or addresses anywhere else are an error. |
| `palette` | Roles `bg`, `surface`, `surface_2`, `text`, `text_muted`, `line`, `accent`, `accent_2`, `c1`…`c8`, per scheme (`light`/`dark`); only `#rrggbb` (anything CSS-like: `look.css_like`) | – |
| `surfaces` | `page`, `masthead`, `section`, `hero`, `tile`, `panel`, `product_header`, `footer`: fills (color, linear/radial/conic gradient, pattern, image, nine-slice image `slice`), radius, border, shadow, sheen, glass, edge shape, padding | 4 fills, 8 stops per gradient, 4 shadows, 1 nine-slice image. Layers only in `page`, `masthead`, `hero`, `product_header`, `footer`. |
| `layers` | `image`, `pattern`, `vector`, `anim`, `video` (only `masthead`, `hero`, `product_header`, bottom layer), `fill`, `fx`, `text_deco`; placement via `anchor`, `offset`, `size`, `rotate`, `opacity`, `mask`, `blend`, `bleed`, `narrow`; `z`: `back` or `front` (effects only) | 6 per surface, 4 for the stage |
| `type` | Roles `display`, `heading`, `text` with a font from `fonts@1` ([Section 15.10](#1510-appendix-fonts1-font-library)) or asset `font`, weight, tracking, style; `scale`, `features`. Controls always keep the client's font. | 4 custom fonts, 400 KiB each |
| `shape` | Radii `s`/`m`/`l`/`xl`; masks from a fixed list (`rect`, `round`, `pill`, `circle`, `squircle`, `hex`, `octagon`, `diamond`, `ticket`, `arch`, `tab`, `slant_l`, `slant_r`, `notch`, `blob_1`…`blob_4`, `star`, `heart`) or a path of `M/L/C/Q/Z` in unit coordinates | Path: 64 segments, 4 subpaths |
| `tiles` | Tile styles: form (`row`, `card`, `cover`, `capsule`, `banner`, `icon_grid`, `list`, `ticket`, `polaroid`, `frame`), aspect ratio, mask, surface, pointer response (`tint`, `lift`, `zoom_art`, `tilt`, `glow`, `reveal`, `sheen`) | 8 |
| `styles` | Named styles for layout building blocks (`surface`, `layers`, title, tile style, `scheme`, `accent`, motion) | 48 |
| `motions` | Custom keyframe motions (properties `x`, `y`, `scale`, `rotate`, `skew_*`, `tilt_*`, `opacity`, `blur`, `brightness`, `saturate`, `tint_alpha`, `glow`, `reveal`, `draw` …, each with a fixed value range; duration, delay, easing including spring, iteration, direction, steps) and predefined motions (`fade`, `rise`, `drop`, `slide_l`, `slide_r`, `zoom_in`, `zoom_out`, `pop`, `blur_in`, `wipe_l`, `wipe_r`, `iris`, `float`, `sway`, `spin_slow`, `breathe`, `lift`, `tilt`, `glow`, `sheen`, `zoom_art`); triggers `enter`, `in_view`, `scroll`, `hover`, `press`, `loop`, `pointer` | 32 motions, 12 keyframes |
| `product` | Design of the product page: header (`product_header`), arrangement (`arrange`), height | Title, and primary button with price and age badge, MUST be visible at 900 × 560 without scrolling. |
| `buttons` | Button styles `primary` (primary button), `secondary` ("…" and the client's secondary actions on the stage), `link` (links and chips from the layout): fills, shape, border, shadow, glow, text color, case, tracking, padding, minimum height, press motion; states `hover`, `press`, `disabled`, `busy` | 3 styles; minimum height 32…64 px |
| `variants` | Time-controlled variants (seasonal looks): `from`/`until` (UTC or local time); changes as a JSON Merge Patch on the base look | 8 variants, at most 400 days. One invalid variant makes the entire look invalid. |

## 15.4 Nine-Slice Images and Buttons

### 15.4.1 Nine-Slice Image

A nine-slice image is a fill in the `fills` of any surface, tile style, style, and button, and also in `fill` layers:

```json
{"slice": "frame", "insets": [8, 8, 8, 8], "width": [12, 12, 12, 12], "center": "fill",
 "repeat": "stretch", "scale": 2, "pixelated": true, "alpha": 1}
```

| Field | Values | Meaning |
| --- | --- | --- |
| `slice` | Key of an asset of kind `image` or `pattern` | Other kinds (`vector`, `anim`, `video`, `font`): error `look.schema` |
| `insets` | 4 integers 0…256 (top, right, bottom, left), in image pixels | Corners stay fixed; edges and center stretch or tile. Top + bottom MUST be less than the height, left + right less than the width; all zero is an error (`look.slice`). |
| `width` | 4 numbers 0…64 px | Drawn width of the borders before `scale`; default `insets` |
| `center` | `fill` (default), `none` | Draw the center or leave it empty |
| `repeat` | `stretch` (default), `repeat`, `round`, `space` | Stretch or tile edges and center |
| `scale` | 0.5…4 (default 1) | Factor for the drawn borders; values outside the range are clamped |
| `pixelated` | `true`/`false` | Enlarge without smoothing (pixel art) |
| `alpha` | 0…1 | Opacity |

1. The image has an edge length of at most 1,024 px.
2. Each drawn border is at most 96 px wide, and at most 24 px in buttons. The checker scales larger values down uniformly (`look.clamped`).
3. Each fill list contains at most one nine-slice image.
4. For contrast, only the center counts (luminance and opacity of the pixels inside the borders). Without a center, or with translucent pixels, the background also counts. The center also decides whether the protection plates may be invisible ([Section 15.5](#155-client-obligations), item 3).
5. The client draws it like CSS `border-image`, from the file re-encoded by the core.

### 15.4.2 Buttons

The button styles are `buttons.primary`, `buttons.secondary`, and `buttons.link`:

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

1. **Fields:**

   | Field | Values |
   | --- | --- |
   | `fills` | 1…4; color, gradients, nine-slice image. Image and pattern fills are an error. |
   | `radius` | `s`, `m`, `l`, `xl`, `pill`, `none` |
   | `mask` | `rect`, `round`, `pill`, `squircle`, `hex`, `octagon`, `slant_l`, `slant_r`, `notch`, `ticket`; default `pill`, or `round` if `radius` is set |
   | `border` | Border |
   | `shadow` | Name from `shape.shadows`, or `none` |
   | `glow` | `color`, `size` 0…24 px, `alpha` 0…0.8 |
   | `text` | Role, `#rrggbb`, or `auto` |
   | `case` | `none`, `upper`, `small_caps` |
   | `tracking` | −0.02…0.2 em |
   | `padding` | 8…40 px, horizontal |
   | `min_height` | 32…64 px; smaller values become 32 (`look.clamped`) |
   | `motion` | `none`, `sink`, `squish`, `pop` |

   The states `hover` (also keyboard focus), `press`, `disabled`, and `busy` carry `fills`, `border`, `shadow`, `glow`, `text`; anything missing is taken from the resting state.
2. If a style is missing, the client draws that button as before. Without `fills`, `primary` is filled with the accent color, and `secondary` and `link` are transparent.
3. The look describes only the surface. The client draws the label, price, icon, progress, and waiting and pause indicators with its own font. There is no field for text, image, or decorative text in the button (such fields: `look.unknown`). The hit area is at least 32 px high.
4. **Contrast:**
   - The text of every state MUST reach 4.5:1 against the button's surface. The checker corrects along the correction ladder ([Section 15.5](#155-client-obligations), item 4), with a plate behind the label as the last step (`look.contrast_fixed`, path `/buttons/…`).
   - The background is every protection plate of the scheme for `primary` and `secondary`, and the page for `link`.
   - `primary` and `secondary` MUST stand out from every protection plate by 3:1 (for nine-slice images, the darkest or lightest part; otherwise every part of the surface), or carry a border of at least 1 px with opacity 0.9 and 3:1. Otherwise the client draws a 2 px ring in the text color of the plate and uses `round` instead of a shape with corners.
5. **Busy:** The client lays its progress bar over `busy`, in a color the checker derives from the accent with 3:1 against `busy` (text on it 4.5:1). **Unavailable:** The client additionally dims `disabled` (opacity, saturation). In this way, a busy or unavailable button always remains distinguishable from the resting state.
6. `motion` takes effect only at motion level `full`. At `reduced` and `off`, and with `prefers-reduced-motion`, only the appearance changes.
7. Button styling does not apply to the frame, dialogs, menus, ratings ([Section 16](16-feedback.md)), or the offer and legal box.

## 15.5 Client Obligations

1. **Frame and stage:** Nothing from the look is drawn outside the stage. The frame is opaque, in client colors and client font, and is always present (sticky at the top). Trust and security states appear only in the frame and in dialogs. The client shows locked and impaired states (Locked, Not connected, maintenance, error, empty) without the look.
2. **Fixed layer order** (from bottom to top):
   1. fills of `page`;
   2. stage layers `back`;
   3. fills of the building block;
   4. layers of the building block `back`;
   5. **content**;
   6. layers `front` (effects only, opacity ≤ 0.4);
   7. **protected elements**;
   8. frame;
   9. dialogs.

   There is no field for a stacking index. No layer receives pointer events, and all layers are hidden from assistive technology.
3. **Protection plates:** opaque, or at least 0.85 opaque, in a color derived from `bg`/`surface`. Over calm, single-color surfaces with sufficient contrast, the plate MAY be invisible; over images, tight gradients, video, and effects it is always visible. The filled pill in the accent color is reserved for the primary button, which MUST stand out from its plate by 3:1.
4. **Contrast** (WCAG 2.2): text 4.5:1, large text 3:1, controls 3:1. The client never rejects a look because of contrast; it corrects in a fixed order (the **correction ladder**):
   1. shift lightness within the same hue;
   2. black/white;
   3. scrim (black or white from 0.55 opacity guarantees 4.5:1);
   4. opaque plate.

   The client determines the background exactly for colors and gradients; for images via the 5th/95th percentile of luminance; for video, animated images, glass, and effects via their coverage (worst case, [Section 15.9](#159-appendix-fx1-effect-library)).
5. **Translation without free text:** Appearance is set only through:
   - CSS variables `--lk-*` on the stage element;
   - classes and data attributes from fixed lists;
   - CSSOM assignments with values the client builds from numbers.

   No `style` elements, no `innerHTML`, no style attributes in markup. The CSP remains `style-src 'self'`, `script-src 'self'`; the only additional requirement is `media-src` for verified videos from the core (`blob:`). Store texts enter the document only as `textContent` and alt text.
6. **Media:**
   - The core loads every file with a hard length limit (`bytes`), verifies hash, kind, and limits, decodes raster images (PNG/APNG, WebP, JPEG), and rebuilds them (the WebView sees only re-encoded files).
   - SVG is not delivered. Vectors use the dedicated format `application/vnd.fsip.vector+json` (paths made of numbers; fill/stroke from roles or `#rrggbb`).
   - Videos (WebM/VP9/AV1, MP4/H.264) are checked via their container metadata: exactly one video track, no audio track, no encryption, no external references, no fragments, at most 1920 × 1080, 30 frames/s, 20 s, and 8 MiB per rendition.
   - Videos play muted, without a control bar, first show their poster frame, have a client pause button, and play at most three times.
7. **Custom fonts:** A client MAY use a font from the store only if it fully verifies and rebuilds it after decoding (tables, glyphs within the permitted box, no hinting programs). If it cannot, it MUST use the fallback font from `fonts@1` (`fallback`) (diagnostic `look.font.disabled`).
8. **Motion:**
   - Levels are `full`, `reduced`, and `off`; `prefers-reduced-motion` and power-saving mode result in `reduced`.
   - Anything that runs by itself stops after 60 s without input and when outside the viewport. "Pause motion" in the frame bar stops everything.
   - Run-time budgets: 2 visible effects (1 per surface), 16 running animations, 2 animated images, 1 video; effects at most 30 frames/s. Exceeding a budget leads to omission, never to an error.
9. **Flash protection** (WCAG 2.3.1):
   - Keyframe motions with more than 3 back-and-forth changes per second in opacity, brightness, glow, or large scaling are an error (`look.flash`); the client omits the motion.
   - Loops with these properties last at least 1,000 ms.
   - The core or the UI, respectively, checks animated images and videos for more than 3 general or red flashes per second (4 × 4 grid, more than a quarter of the area, change in luminance ≥ 10 %). Affected files appear only as a still image (`look.flash_blocked`).
10. **Synchronization:**
    - The look is loaded during the normal synchronization ([Section 4.5](04-discovery-and-trust.md#45-update-order)), with all files in a fixed order, independent of window size, scheme, or motion level. Exceptions: one video rendition per video, selected by platform; variants selected by date.
    - Until everything has been verified, the client shows the previous look or the default. There is no partially loaded state.
    - The resolved look is stored per (hash of the look, checker version).
11. **Opt-out:**
    - User settings: "Use store designs" (On / Colours only / Off), "Motion in stores" (Full / Reduced / Off), "Play videos in stores", "Use fonts from stores", and, per store, "Use this store's design".
    - If the look is off, the client loads neither the look nor its files.
    - The look is switched off automatically in the Locked state, with forced colors or system high contrast, and for a rejected look.
12. **Fallback:**
    - Schema or budget error, or an invalid variant → the entire look is rejected, the default is used, and the store menu shows the code.
    - A single broken file → only its uses are dropped.
    - Unknown effect → `fallback`, or the layer is dropped.
    - Unknown fields → ignored.

## 15.6 Budgets (Errors in the Document)

| Budget | Limit |
| --- | --- |
| Document | 256 KiB, depth 12 |
| Files without video, all variants | 16 MiB, 64 entries, 96 megapixels decoded |
| Single image / pattern / animated image | 3840 px edge and 8.3 megapixels, 1.5 MiB / 16…1024 px, 256 KiB / 1024 px, 150 frames, 10 s, 2 MiB, at least 40 ms per frame |
| Video | 8 MiB per rendition, 2 per look (4 with variants) |
| Vector | 256 KiB, 256 paths, 8,000 segments |
| Fonts | 4 files, 400 KiB per file |
| Styles / tile styles / motions / shadows / variants | 48 / 8 / 32 / 4 / 8 |
| Nine-slice image | Image edge 1,024 px; borders in whole pixels 0…256, top + bottom < height, left + right < width; drawn 96 px per border (buttons 24 px); `scale` 0.5…4; 1 per fill list |
| Buttons | 3 styles; minimum height 32…64 px, padding 8…40 px, glow 24 px |

## 15.7 Diagnostics

Client, tools, and server share a common catalog of diagnostics. Each diagnostic states a code, a kind (error, notice), a JSON Pointer, and a text that says what the situation is and what to do.

`look.json`, `look.version`, `look.schema`, `look.css_like`, `look.asset.ref`, `look.asset.missing`, `look.asset.mismatch`, `look.asset.format`, `look.asset.broken`, `look.asset.limit`, `look.budget.bytes`, `look.budget.pixels`, `look.budget.count`, `look.budget.layers`, `look.font.rejected`, `look.font.disabled`, `look.font.fallback`, `look.video.audio`, `look.video.format`, `look.flash`, `look.flash_blocked`, `look.contrast_fixed`, `look.motion.clamped`, `look.clamped`, `look.unknown`, `look.fx.unknown`, `look.alt_missing`, `look.variant.expired`, `look.slice` (borders of a nine-slice image do not fit the image, image too large, two nine-slice images in one fill list).

Tools MAY check more strictly than the client, never more leniently.

## 15.8 Checking Before Publication

1. CLI, Studio, and server use the same checker as the reference client (`fsip-look`; the checker version appears in the resolved look).
2. `fsip publish` always checks the look. Errors prevent publication; `--look off` publishes without a look.
3. `POST {admin}/publish` checks the look "as a client would", with all files and variants ([Section 14.5](14-administration.md#145-publishing)). Errors: `422 inconsistent`, with the diagnostics in `errors`.
4. A static server without `admin@1` cannot check; there, only the client provides protection.

## 15.9 Appendix `fx@1`: Effect Library

| Group | Names | `front` permitted |
| --- | --- | --- |
| Precipitation | `snow`, `rain`, `petals`, `leaves`, `confetti` (only with `enter`, at most 3 s), `embers`, `bubbles`, `dust` | yes |
| Sky | `stars`, `starfield`, `aurora`, `clouds`, `fog`, `fireflies`, `particles_soft` | no |
| Light | `light_rays`, `bokeh`, `spotlight`, `glints`, `vignette` (static, only darkens) | only `vignette` |
| Surface | `waves`, `ripples`, `flow`, `mesh_gradient`, `caustics` | no |
| Material | `grain`, `paper`, `scanlines`, `halftone`, `noise` | yes |
| Pattern | `grid_floor`, `dots`, `lines`, `topography`, `circuit` | no |

1. **Common parameters:** `alpha` 0…1, `seed` (integer), `z` (`back`/`front`), `fallback` (a name from `fx@1`, or `none`).
2. **Per-effect parameters:** `density`, `speed`, `size`, `wind`, `colors` (up to 3, `#rrggbb` or role), `angle`, `spread`, `intensity`, `scale`, `amplitude`, `height`, `perspective`, `animate`.
3. Values outside the range are clamped; unknown parameters are ignored.
4. At `reduced`, the client shows a still image with the same seed. At `off`, it shows nothing except `grain`, `paper`, `vignette`, `halftone`, `dots`, `lines`.
5. A client MAY render only a subset of the library; for the remaining names, `fallback` applies.
6. For contrast calculation, each effect defines a coverage (share and brightness of the drawn particles), with which the checker determines the worst-case background.

## 15.10 Appendix `fonts@1`: Font Library

Names that every client with `look@1` knows (category in parentheses):

| Category | Names |
| --- | --- |
| Sans | `inter`, `atkinson_next`, `space_grotesk`, `bricolage`, `archivo` |
| Serif | `source_serif`, `fraunces`, `playfair`, `lora` |
| Display | `anton`, `bebas_neue`, `oswald`, `dm_serif_display`, `cinzel` |
| Rounded | `nunito`, `baloo` |
| Mono | `jetbrains_mono`, `atkinson_mono`, `orbitron` |
| Pixel | `pixelify`, `press_start`, `silkscreen` |
| Handwriting | `caveat` |
| World script | `noto_sans`, `noto_serif` |

1. All fonts are licensed under the SIL Open Font License.
2. A client MAY bundle only a subset; for the remaining names it uses a bundled font of the same category.
3. A store cannot load a font through a name the client does not know.
