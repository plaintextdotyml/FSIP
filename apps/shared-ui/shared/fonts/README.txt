Fonts of the FSIP client and FSIP Studio. Bundled locally; nothing is fetched from the network.

InterVariable.woff2                      UI text (variable weight 100-900, optical size 14-32)
InterVariable-Italic.woff2               UI text, italic (descriptions)
AtkinsonHyperlegibleMono-Variable.woff2  Server IDs, paths, hashes, keys

Inter 4.1: github.com/rsms/inter (release Inter-4.1.zip), SIL Open Font License 1.1
(OFL-Inter.txt). Atkinson Hyperlegible Mono: google/fonts (ofl/atkinsonhyperlegiblemono),
SIL Open Font License 1.1 (OFL-AtkinsonHyperlegibleMono.txt).
Both subset to Latin (Basic, Latin-1, Latin Extended-A, punctuation, euro sign, arrows,
check mark) and stored as WOFF2 with fonttools pyftsubset. Neither font declares a
Reserved Font Name.

Font library of store designs (look@1, `fonts@1`, only on the stage of a store, never for
client controls, prices, age plaques or legal lines):

Fraunces-Variable.woff2 / Fraunces-Italic-Variable.woff2  lib:fraunces (serif; opsz, wght;
                                         SOFT and WONK pinned to 0)
SpaceGrotesk-Variable.woff2              lib:space_grotesk (grotesque, wght)
BebasNeue-Regular.woff2                  lib:bebas_neue (poster)
Nunito-Variable.woff2                    lib:nunito (rounded, wght)
PixelifySans-Variable.woff2              lib:pixelify (pixel, wght)

All from google/fonts (ofl/fraunces, ofl/spacegrotesk, ofl/bebasneue, ofl/nunito,
ofl/pixelifysans), SIL Open Font License 1.1 (OFL-*.txt), none declares a Reserved Font
Name. Subset to Latin like Inter (fonttools pyftsubset, hinting removed, WOFF2). Other
names of `fonts@1` are drawn with a bundled font of the same kind (crates/fsip-look,
fonts.rs); the Inter and Atkinson Mono files above serve lib:inter and lib:atkinson_mono.
