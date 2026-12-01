# Fonts embedded in statement PDFs

Besides the fonts Typst ships (`typst-assets`: Libertinus Serif, New Computer Modern, DejaVu Sans
Mono), statement templates can use:

- **Liberation Sans** (metric-compatible with Arial / Helvetica)
- **Liberation Serif** (metric-compatible with Times New Roman)

From Liberation Fonts 2.1.5 (`liberation-fonts-ttf-2.1.5.tar.gz`, the official release at
https://github.com/liberationfonts/liberation-fonts/releases/tag/2.1.5), unmodified, under the SIL
Open Font License 1.1: see `LICENSE-Liberation.txt`. They're compiled into the binary
(`src/lib.rs`) and embedded (subset) in the PDFs that use them, which the licence allows.
